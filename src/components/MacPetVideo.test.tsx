import { StrictMode } from "react";
import { act, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MacPetVideo } from "./MacPetVideo";
import { petVideoPixels } from "../lib/petVideoAlpha";

let contexts: Array<{
  canvas: HTMLCanvasElement;
  pixels: Uint8ClampedArray;
  clearRect: ReturnType<typeof vi.fn>;
  drawImage: ReturnType<typeof vi.fn>;
  getImageData: ReturnType<typeof vi.fn>;
  putImageData: ReturnType<typeof vi.fn>;
}>;

beforeEach(() => {
  contexts = [];
  vi.stubGlobal("fetch", vi.fn(async () => ({ ok: true, blob: async () => new Blob(["webm"], { type: "video/webm" }) })));
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(function (this: HTMLCanvasElement) {
    const pixels = new Uint8ClampedArray([0, 0, 0, 255]);
    const context = {
      canvas: this, pixels, clearRect: vi.fn(),
      drawImage: vi.fn((source: HTMLVideoElement) => {
        // Colour is black; the independent grayscale video encodes alpha=127.
        pixels.set(source.classList.contains("pet-alpha-mask") ? [127, 127, 127, 255] : [0, 0, 0, 255]);
      }),
      getImageData: vi.fn(() => ({ data: pixels })),
      putImageData: vi.fn((image: ImageData) => pixels.set(image.data)),
    };
    contexts.push(context);
    return context as unknown as CanvasRenderingContext2D;
  });
  vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(function (this: HTMLMediaElement) {
    Object.defineProperty(this, "paused", { configurable: true, value: false });
    return Promise.resolve();
  });
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(function (this: HTMLMediaElement) {
    Object.defineProperty(this, "paused", { configurable: true, value: true });
  });
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
});

afterEach(() => vi.unstubAllGlobals());

const props = { src: "media://localhost/pet/fish/idle.webm", alphaSrc: "media://localhost/pet-alpha/fish/idle.webm", entry: "idle.webm", playing: false };
const flush = async () => { await act(async () => { await Promise.resolve(); await Promise.resolve(); }); };

function decoded(video: HTMLVideoElement, readyState = 2) {
  for (const [key, value] of Object.entries({ readyState, videoWidth: 1, videoHeight: 1 })) {
    Object.defineProperty(video, key, { configurable: true, value });
  }
}

describe("MacPetVideo", () => {
  it("uses origin-clean data URLs in packaged apps and releases videos on StrictMode cleanup", async () => {
    const ready = vi.fn();
    const { container, unmount } = render(<StrictMode><MacPetVideo {...props} onReady={ready} /></StrictMode>);
    await flush();
    const [colour, alpha] = [...container.querySelectorAll("video")];
    await waitFor(() => {
      expect(colour.getAttribute("src")).toMatch(/^data:video\/webm;base64,/);
      expect(alpha.getAttribute("src")).toMatch(/^data:video\/webm;base64,/);
    });
    decoded(colour);
    decoded(alpha, 0);
    fireEvent.loadedData(colour);
    expect(ready).not.toHaveBeenCalled();
    decoded(alpha);
    fireEvent.loadedData(alpha);
    expect(ready).toHaveBeenCalledExactlyOnceWith(colour);
    const visible = contexts.filter((context) => context.canvas === container.querySelector("canvas")).at(-1)!;
    expect([...visible.pixels]).toEqual([0, 0, 0, 127]);
    expect(petVideoPixels(colour)).toBe(container.querySelector("canvas"));
    fireEvent.loadedData(colour);
    expect(ready).toHaveBeenCalledTimes(1);
    unmount();
    expect(petVideoPixels(colour)).toBe(colour);
    expect(colour.hasAttribute("src")).toBe(false);
    expect(alpha.hasAttribute("src")).toBe(false);
  });

  it("does not attach a late data URL after unmounting", async () => {
    const failed = vi.fn();
    const { container, unmount } = render(<MacPetVideo {...props} onError={failed} />);
    const colour = container.querySelector("video")!;
    await flush();
    unmount();
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(colour.hasAttribute("src")).toBe(false);
    expect(failed).not.toHaveBeenCalled();
  });

  it("synchronizes imperative seek/play/pause and forwards one-shot completion", async () => {
    const ended = vi.fn();
    const { container } = render(<MacPetVideo {...props} loop={false} onEnded={ended} />);
    await flush();
    const [colour, alpha] = [...container.querySelectorAll("video")];
    decoded(colour);
    decoded(alpha);
    fireEvent.loadedData(alpha);
    colour.currentTime = 2;
    fireEvent.seeked(colour);
    expect(alpha.currentTime).toBe(2);
    await act(async () => { await colour.play(); fireEvent.play(colour); });
    expect(alpha.paused).toBe(false);
    colour.pause();
    fireEvent.pause(colour);
    expect(alpha.paused).toBe(true);
    expect(colour.loop).toBe(false);
    expect(alpha.loop).toBe(false);
    fireEvent.ended(colour);
    expect(ended).toHaveBeenCalledExactlyOnceWith(colour);
  });

  it("continues ordinary opaque WebM even if its alpha request fails before colour loads", async () => {
    const ready = vi.fn();
    const failed = vi.fn();
    vi.mocked(fetch).mockImplementation(async (url) => ({ ok: !String(url).includes("pet-alpha"), status: 404, blob: async () => new Blob() } as Response));
    const { container } = render(<MacPetVideo {...props} onReady={ready} onError={failed} />);
    await flush();
    const colour = container.querySelector("video")!;
    expect(ready).not.toHaveBeenCalled();
    decoded(colour);
    fireEvent.loadedData(colour);
    expect(ready).toHaveBeenCalledExactlyOnceWith(colour);
    expect(failed).not.toHaveBeenCalled();
    expect(colour.classList.contains("pet-alpha-colour")).toBe(false);
    expect(container.querySelector("canvas")!.hidden).toBe(true);
    expect(petVideoPixels(colour)).toBe(colour);
  });

  it("does not turn an interrupted play into an animation failure", async () => {
    const failed = vi.fn();
    const { container, rerender } = render(<MacPetVideo {...props} onError={failed} />);
    await flush();
    await waitFor(() => expect(container.querySelector("video")!.hasAttribute("src")).toBe(true));
    vi.mocked(HTMLMediaElement.prototype.play).mockRejectedValue(new DOMException("Paused during load", "AbortError"));
    rerender(<MacPetVideo {...props} playing onError={failed} />);
    await flush();
    expect(container.querySelector("canvas")).not.toBeNull();
    expect(failed).not.toHaveBeenCalled();
  });

  it("only presents fully composited pixels, never clears or draws opaque colour on the visible canvas", async () => {
    const { container } = render(<MacPetVideo {...props} />);
    await flush();
    const [colour, alpha] = [...container.querySelectorAll("video")];
    decoded(colour);
    decoded(alpha);
    fireEvent.loadedData(alpha);
    const visible = contexts.find((context) => context.canvas === container.querySelector("canvas"))!;
    expect(visible.putImageData).toHaveBeenCalledTimes(1);
    expect([...visible.pixels]).toEqual([0, 0, 0, 127]);
    expect(visible.clearRect).not.toHaveBeenCalled();
    expect(visible.drawImage).not.toHaveBeenCalled();
    expect(visible.getImageData).not.toHaveBeenCalled();
  });

  it("holds the outgoing composited frame when paused, including late decoder events", async () => {
    const { container, rerender } = render(<MacPetVideo {...props} playing />);
    await flush();
    const [colour, alpha] = [...container.querySelectorAll("video")];
    decoded(colour);
    decoded(alpha);
    fireEvent.loadedData(alpha);
    const visible = contexts.find((context) => context.canvas === container.querySelector("canvas"))!;
    expect(visible.putImageData).toHaveBeenCalled();

    rerender(<MacPetVideo {...props} playing={false} />);
    visible.putImageData.mockClear();
    fireEvent.pause(colour);
    fireEvent.seeked(alpha);
    fireEvent.loadedData(colour);
    expect(colour.paused).toBe(true);
    expect(alpha.paused).toBe(true);
    expect(visible.putImageData).not.toHaveBeenCalled();
    expect([...visible.pixels]).toEqual([0, 0, 0, 127]);
  });

  it("keeps the last good frame through a transient decoder read failure and recovers on the next frame", async () => {
    const failed = vi.fn();
    const { container } = render(<MacPetVideo {...props} playing onError={failed} />);
    await flush();
    const [colour, alpha] = [...container.querySelectorAll("video")];
    decoded(colour);
    decoded(alpha);
    fireEvent.loadedData(alpha);
    const visible = contexts.find((context) => context.canvas === container.querySelector("canvas"))!;
    const mask = contexts.find((context) => context.drawImage.mock.calls.some(([source]) => source === alpha))!;
    const count = visible.putImageData.mock.calls.length;
    mask.getImageData.mockImplementationOnce(() => { throw new DOMException("Frame is changing", "InvalidStateError"); });
    fireEvent.seeked(alpha);
    expect(failed).not.toHaveBeenCalled();
    expect(visible.putImageData).toHaveBeenCalledTimes(count);
    expect([...visible.pixels]).toEqual([0, 0, 0, 127]);
    fireEvent.seeked(alpha);
    expect(visible.putImageData).toHaveBeenCalledTimes(count + 1);
  });

  it("reuses cached data URLs across rapid remounts without issuing duplicate fetches", async () => {
    const first = render(<MacPetVideo {...props} />);
    await flush();
    await waitFor(() => expect(first.container.querySelector("video")!.hasAttribute("src")).toBe(true));
    expect(fetch).toHaveBeenCalledTimes(2);
    first.unmount();

    const second = render(<MacPetVideo {...props} />);
    await flush();
    await waitFor(() => expect(second.container.querySelector("video")!.hasAttribute("src")).toBe(true));
    expect(fetch).toHaveBeenCalledTimes(2);
    second.unmount();
  });

  it("steers alpha playbackRate on moderate active-playback drift instead of hard-seeking and dropping frames", async () => {
    const { container } = render(<MacPetVideo {...props} playing />);
    await flush();
    const [colour, alpha] = [...container.querySelectorAll("video")];
    decoded(colour);
    decoded(alpha);
    fireEvent.loadedData(colour);
    fireEvent.loadedData(alpha);
    const visible = contexts.find((context) => context.canvas === container.querySelector("canvas"))!;
    await act(async () => { await colour.play(); fireEvent.play(colour); });
    visible.putImageData.mockClear();

    let alphaSeeks = 0;
    let alphaTime = 1.0;
    Object.defineProperty(colour, "currentTime", { configurable: true, get: () => 1.15 });
    Object.defineProperty(alpha, "currentTime", {
      configurable: true,
      get: () => alphaTime,
      set: (next: number) => {
        alphaSeeks += 1;
        alphaTime = next;
      },
    });

    fireEvent.seeked(alpha);
    expect(alphaSeeks).toBe(0);
    expect(alpha.playbackRate).toBeGreaterThan(1.05);
    expect(visible.putImageData).toHaveBeenCalledTimes(1);
  });

  it("composites directly on GPU via WebGL without 2D getImageData readbacks and releases context on unmount", async () => {
    const loseContext = vi.fn();
    const texImage2D = vi.fn();
    const drawArrays = vi.fn();
    class FakeWebGLRenderingContext {
      VERTEX_SHADER = 0x8b31;
      FRAGMENT_SHADER = 0x8b30;
      COMPILE_STATUS = 0x8b81;
      LINK_STATUS = 0x8b82;
      TEXTURE_2D = 0x0de1;
      TEXTURE0 = 0x84c0;
      TEXTURE1 = 0x84c1;
      TEXTURE_WRAP_S = 0x2802;
      TEXTURE_WRAP_T = 0x2803;
      TEXTURE_MIN_FILTER = 0x2801;
      TEXTURE_MAG_FILTER = 0x2800;
      CLAMP_TO_EDGE = 0x812f;
      LINEAR = 0x2601;
      ARRAY_BUFFER = 0x8892;
      STATIC_DRAW = 0x88e4;
      FLOAT = 0x1406;
      RGBA = 0x1908;
      UNSIGNED_BYTE = 0x1401;
      TRIANGLE_STRIP = 0x0005;
      BLEND = 0x0be2;
      DEPTH_TEST = 0x0b71;
      isContextLost = () => false;
      createShader = () => ({});
      shaderSource = vi.fn();
      compileShader = vi.fn();
      getShaderParameter = () => true;
      deleteShader = vi.fn();
      createProgram = () => ({});
      attachShader = vi.fn();
      linkProgram = vi.fn();
      getProgramParameter = () => true;
      deleteProgram = vi.fn();
      useProgram = vi.fn();
      disable = vi.fn();
      createBuffer = () => ({});
      bindBuffer = vi.fn();
      bufferData = vi.fn();
      deleteBuffer = vi.fn();
      createTexture = () => ({});
      activeTexture = vi.fn();
      bindTexture = vi.fn();
      texParameteri = vi.fn();
      deleteTexture = vi.fn();
      getAttribLocation = () => 0;
      enableVertexAttribArray = vi.fn();
      vertexAttribPointer = vi.fn();
      getUniformLocation = () => ({});
      uniform1i = vi.fn();
      texImage2D = texImage2D;
      viewport = vi.fn();
      drawArrays = drawArrays;
      getExtension = (name: string) => (name === "WEBGL_lose_context" ? { loseContext } : null);
    }
    vi.stubGlobal("WebGLRenderingContext", FakeWebGLRenderingContext);
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(function (this: HTMLCanvasElement, kind: string) {
      if (kind === "webgl") return new FakeWebGLRenderingContext() as unknown as CanvasRenderingContext2D;
      return null;
    });

    const ready = vi.fn();
    const { container, unmount } = render(<MacPetVideo {...props} onReady={ready} />);
    await flush();
    const [colour, alpha] = [...container.querySelectorAll("video")];
    decoded(colour);
    decoded(alpha);
    fireEvent.loadedData(colour);
    fireEvent.loadedData(alpha);

    expect(ready).toHaveBeenCalledExactlyOnceWith(colour);
    expect(texImage2D).toHaveBeenCalledTimes(2);
    expect(drawArrays).toHaveBeenCalledTimes(1);
    expect(contexts).toHaveLength(0);

    unmount();
    expect(loseContext).toHaveBeenCalledTimes(1);
  });
});
