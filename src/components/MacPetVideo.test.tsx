import { StrictMode } from "react";
import { act, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MacPetVideo } from "./MacPetVideo";
import { clearPetVideoData, preloadMacPetVideoData } from "../lib/macPetVideoSource";
import { petVideoPixels } from "../lib/petVideoAlpha";
import petStyles from "../styles/pet.css?raw";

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

function decoded(video: HTMLVideoElement, readyState = 2, videoWidth = 1, videoHeight = 1) {
  for (const [key, value] of Object.entries({ readyState, videoWidth, videoHeight })) {
    Object.defineProperty(video, key, { configurable: true, value });
  }
}

function mockMediaSource() {
  const sources: Source[] = [];
  class Source {
    constructor() { sources.push(this); }
    static isTypeSupported = (type: string) => type === "video/webm";
    readyState = "open";
    onsourceopen: (() => void) | null = null;
    buffer = {
      appendBuffer: vi.fn(),
      onupdateend: null as (() => void) | null,
      updating: false,
      buffered: { length: 1, start: () => 0, end: () => 1 },
    };
    addSourceBuffer = vi.fn(() => this.buffer);
    endOfStream = vi.fn();
  }
  vi.stubGlobal("MediaSource", Source);
  vi.mocked(fetch).mockImplementation(async () => ({ ok: true, arrayBuffer: async () => new ArrayBuffer(5) } as Response));
  return sources;
}

describe("MacPetVideo", () => {
  it("evicts cold bytes first and keeps sharing the recently used clip", async () => {
    mockMediaSource();
    const reads: string[] = [];
    vi.mocked(fetch).mockImplementation(async (url) => {
      reads.push(String(url));
      const bytes = String(url).startsWith("large") ? 17 : 4;
      return { ok: true, arrayBuffer: async () => new ArrayBuffer(bytes * 1024 * 1024) } as Response;
    });
    const preload = async (key: string) => {
      preloadMacPetVideoData(key, "mask");
      await flush();
    };
    await preload("idle");
    await preload("drag");
    await preload("jump");
    await preload("idle");
    await preload("turn");
    await preload("large");
    await preload("idle");
    expect(reads).toEqual(["idle", "mask", "drag", "jump", "turn", "large"]);
    await preload("drag");
    expect(reads.at(-1)).toBe("drag");
    clearPetVideoData();
    await preload("idle");
    expect(reads.slice(-2)).toEqual(["idle", "mask"]);
  });

  it("plays automatic layers from cached bytes without retaining a MediaSource per action", async () => {
    const sources = mockMediaSource();
    const ready = vi.fn();
    const ended = vi.fn();
    preloadMacPetVideoData(props.src, props.alphaSrc);
    const layer = (key: number, active: boolean) => (
      <MacPetVideo {...props} key={key} hidden={!active} playing loop={false}
        videoMode={active ? "normal" : "automatic"} onReady={ready} onEnded={ended} />
    );
    const { container, rerender, unmount } = render(layer(1, false));
    const [colour, alpha] = [...container.querySelectorAll("video")];
    for (const video of [colour, alpha]) {
      await waitFor(() => expect(video.src).toMatch(/^data:video\/webm;base64,/));
      expect(video.hidden).toBe(false);
      expect(video.style.display).not.toBe("none");
      expect(video.paused).toBe(true);
    }
    expect(colour.classList.contains("pet-alpha-colour")).toBe(true);
    const canvas = container.querySelector("canvas")!;
    expect(canvas.hidden).toBe(true);
    decoded(colour);
    fireEvent.loadedData(colour);
    expect(ready).not.toHaveBeenCalled();
    decoded(alpha);
    fireEvent.loadedData(alpha);
    expect(ready).toHaveBeenCalledExactlyOnceWith(colour);
    rerender(layer(1, true));
    expect(colour.paused).toBe(false);
    expect(alpha.paused).toBe(false);
    fireEvent.ended(colour);
    expect(ended).toHaveBeenCalledExactlyOnceWith(colour);
    rerender(<MacPetVideo {...props} key={1} className="pet-crossfade-out" />);
    expect(canvas.width).toBeGreaterThan(0);
    expect(canvas.height).toBeGreaterThan(0);
    rerender(layer(2, false));
    expect([canvas.width, canvas.height]).toEqual([0, 0]);
    expect(colour.hasAttribute("src")).toBe(false);
    expect(alpha.hasAttribute("src")).toBe(false);
    await waitFor(() => expect(container.querySelector("video")!.src).toMatch(/^data:/));
    unmount();
    expect(sources).toHaveLength(0);
    expect(fetch).toHaveBeenCalledTimes(2);
  });

  it("keeps oversized automatic clips on the buffered path without building large data URLs", async () => {
    const sources = mockMediaSource();
    const read = vi.spyOn(FileReader.prototype, "readAsDataURL");
    vi.mocked(fetch).mockImplementation(async () => ({
      ok: true, arrayBuffer: async () => new ArrayBuffer(4 * 1024 * 1024),
    } as Response));
    const { container } = render(<MacPetVideo {...props} videoMode="automatic" hidden />);
    await waitFor(() => expect(sources).toHaveLength(2));
    expect([...container.querySelectorAll("video")].map((video) => video.srcObject)).toEqual(sources);
    expect(read).not.toHaveBeenCalled();
    expect(fetch).toHaveBeenCalledTimes(2);
  });

  it("retries both planes from cached bytes when WebKit rejects a native action", async () => {
    const sources = mockMediaSource();
    const failed = vi.fn();
    const { container } = render(<MacPetVideo {...props} videoMode="automatic" hidden onError={failed} />);
    const [colour, alpha] = [...container.querySelectorAll("video")];
    await waitFor(() => expect(alpha.src).toMatch(/^data:/));
    fireEvent.error(alpha);
    await flush();
    expect([colour.srcObject, alpha.srcObject]).toEqual(sources);
    expect(sources).toHaveLength(2);
    expect(colour.style.display).toBe("none");
    expect(alpha.style.display).toBe("none");
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(failed).not.toHaveBeenCalled();
  });

  it("primes both standby planes and resumes the same buffers on play without losing bytes", async () => {
    const sources = mockMediaSource();
    const bytes = new ArrayBuffer(1024 * 1024);
    vi.mocked(fetch).mockImplementation(async () => ({ ok: true, arrayBuffer: async () => bytes } as Response));
    const { container, rerender } = render(<MacPetVideo {...props} hidden videoMode="standby" />);
    await flush();
    const videos = [...container.querySelectorAll("video")];
    for (const source of sources) {
      source.onsourceopen!();
      source.buffer.onupdateend!();
      expect(source.endOfStream).not.toHaveBeenCalled();
      expect(source.buffer.appendBuffer).toHaveBeenCalledOnce();
    }
    rerender(<MacPetVideo {...props} playing />);
    await flush();
    expect(sources).toHaveLength(2);
    for (const [i, video] of videos.entries()) {
      fireEvent.play(video);
      fireEvent.play(video);
      const source = sources[i];
      expect(source.buffer.appendBuffer).toHaveBeenCalledTimes(2);
      const [[head], [tail]] = source.buffer.appendBuffer.mock.calls;
      expect([head.buffer, tail.buffer]).toEqual([bytes, bytes]);
      expect(head.byteOffset).toBe(0);
      expect(tail.byteOffset).toBe(head.byteLength);
      expect(tail.byteLength + head.byteLength).toBe(bytes.byteLength);
      source.buffer.onupdateend!();
      expect(source.endOfStream).toHaveBeenCalledOnce();
    }
    expect(fetch).toHaveBeenCalledTimes(2);
  });

  it("finishes a short preroll or one overtaken by play, and never appends after teardown", async () => {
    const sources = mockMediaSource();
    vi.mocked(fetch).mockImplementation(async () => ({ ok: true, arrayBuffer: async () => new ArrayBuffer(1024 * 1024) } as Response));
    const { container, unmount } = render(<MacPetVideo {...props} hidden videoMode="standby" />);
    await flush();
    const [colour, alpha] = [...container.querySelectorAll("video")];
    for (const source of sources) source.onsourceopen!();
    sources[0].buffer.buffered.length = 0;
    sources[0].buffer.onupdateend!();
    expect(sources[0].buffer.appendBuffer).toHaveBeenCalledTimes(2);
    sources[1].buffer.updating = true;
    await alpha.play();
    fireEvent.play(alpha);
    expect(sources[1].buffer.appendBuffer).toHaveBeenCalledOnce();
    sources[1].buffer.updating = false;
    sources[1].buffer.onupdateend!();
    expect(sources[1].buffer.appendBuffer).toHaveBeenCalledTimes(2);
    unmount();
    fireEvent.play(colour);
    expect(sources[0].buffer.appendBuffer).toHaveBeenCalledTimes(2);
    expect(sources[1].buffer.onupdateend).toBeNull();
  });

  it("composites both first frames and keeps them visible until both decoders resume", async () => {
    mockMediaSource();
    const create = document.createElement.bind(document);
    const frames: Array<() => void> = [];
    const cancel = vi.fn();
    vi.spyOn(document, "createElement").mockImplementation((tag, options) => {
      const element = create(tag, options);
      if (element instanceof HTMLVideoElement) {
        element.requestVideoFrameCallback = (callback) => frames.push(() => callback(0, {} as VideoFrameCallbackMetadata));
        element.cancelVideoFrameCallback = cancel;
      }
      return element;
    });
    render(<style>{petStyles}</style>);
    const ready = vi.fn();
    const preview = (playing: boolean) => <div className="pet-frames">
      <MacPetVideo {...props} playing={playing} onReady={ready} alt="Whale" />
    </div>;
    const { container, rerender, unmount } = render(preview(false));
    await flush();
    const [colour, alpha] = [...container.querySelectorAll("video")];
    for (const video of [colour, alpha]) {
      expect(getComputedStyle(video).display).toBe("none");
      decoded(video);
      fireEvent.loadedData(video);
    }
    frames[1]();
    expect(ready).not.toHaveBeenCalled();
    act(() => frames[0]());
    expect(ready).toHaveBeenCalledExactlyOnceWith(colour);
    expect(colour.getAttribute("aria-label")).toBe("Whale");
    const visible = contexts.find((context) => context.canvas === container.querySelector("canvas"))!;
    visible.putImageData.mockClear();
    rerender(preview(true));
    for (const video of [colour, alpha]) expect(getComputedStyle(video).display).not.toBe("none");
    fireEvent.play(colour);
    frames[2]();
    expect(visible.putImageData).not.toHaveBeenCalled();
    frames[3]();
    expect(visible.putImageData).toHaveBeenCalledOnce();
    unmount();
    expect(cancel).toHaveBeenCalledWith(5);
  });

  it("shares bytes across rapid action switches and detaches each decoder independently", async () => {
    const sources = mockMediaSource();
    const ready = vi.fn();
    const first = render(<StrictMode><MacPetVideo {...props} onReady={ready} /></StrictMode>);
    await flush();
    const [colour, alpha] = [...first.container.querySelectorAll("video")];
    expect([colour.srcObject, alpha.srcObject]).toEqual(sources);
    for (const source of sources) {
      source.onsourceopen!();
      expect(source.buffer.appendBuffer).toHaveBeenCalledOnce();
      source.buffer.onupdateend!();
      expect(source.endOfStream).toHaveBeenCalledOnce();
    }
    decoded(colour);
    fireEvent.loadedData(colour);
    fireEvent.loadedData(alpha);
    expect(ready).not.toHaveBeenCalled();
    decoded(alpha);
    fireEvent.resize(alpha);
    expect(ready).toHaveBeenCalledExactlyOnceWith(colour);
    first.unmount();
    expect([colour.srcObject, alpha.srcObject]).toEqual([null, null]);

    const second = render(<MacPetVideo {...props} />);
    await flush();
    expect(fetch).toHaveBeenCalledTimes(2);
    sources[2].onsourceopen!();
    expect(sources[2].buffer.appendBuffer.mock.calls[0][0]).toBe(sources[0].buffer.appendBuffer.mock.calls[0][0]);
    second.container.remove();
    sources[3].onsourceopen!();
    expect(sources[3].addSourceBuffer).not.toHaveBeenCalled();
    second.unmount();
    expect(sources[2].buffer.onupdateend).toBeNull();
    expect(sources[3].onsourceopen).toBeNull();
  });

  it("retries an unsupported MediaSource clip from the same bytes only once", async () => {
    const sources = mockMediaSource();
    const failed = vi.fn();
    const { container } = render(<MacPetVideo {...props} onError={failed} />);
    await flush();
    const colour = container.querySelector("video")!;
    sources[0].onsourceopen!();
    fireEvent.error(colour);
    await waitFor(() => expect(colour.src).toMatch(/^data:video\/webm;base64,/));
    expect(sources[0].buffer.onupdateend).toBeNull();
    expect(colour.srcObject).toBeNull();
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(failed).not.toHaveBeenCalled();
    fireEvent.error(colour);
    expect(failed).toHaveBeenCalledOnce();
  });

  it("uses origin-clean data URLs without MediaSource and releases videos on StrictMode cleanup", async () => {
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

  it.each(["normal", "automatic"] as const)("ignores a late %s data URL after unmounting", async (videoMode) => {
    if (videoMode === "automatic") mockMediaSource();
    const failed = vi.fn();
    const { container, unmount } = render(<MacPetVideo {...props} videoMode={videoMode} onError={failed} />);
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

  it("shares one GPU context across animations and keeps each layer's bitmap until the next frame", async () => {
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
    const firstContext = new FakeWebGLRenderingContext();
    const open = vi.fn(() => new FakeWebGLRenderingContext()).mockReturnValueOnce(firstContext);
    const publish = vi.fn();
    const draws: Array<{ globalCompositeOperation: string; drawImage: typeof publish }> = [];
    vi.stubGlobal("OffscreenCanvas", class {
      getContext = open;
    });
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(function (this: HTMLCanvasElement, kind: string) {
      if (kind !== "2d") return null;
      const display = { globalCompositeOperation: "source-over", drawImage: publish };
      draws.push(display);
      return display as unknown as CanvasRenderingContext2D;
    });

    const ready = vi.fn();
    const { container, unmount } = render(<MacPetVideo {...props} onReady={ready} />);
    const next = render(<MacPetVideo {...props} hidden />);
    await flush();
    const [colour, alpha] = [...container.querySelectorAll("video")];
    const visibleCanvas = container.querySelector("canvas")!;
    expect([visibleCanvas.width, visibleCanvas.height]).toEqual([300, 150]);
    decoded(colour, 2, 720, 1280);
    decoded(alpha, 2, 720, 1280);
    fireEvent.loadedData(colour);
    fireEvent.loadedData(alpha);

    expect([visibleCanvas.width, visibleCanvas.height]).toEqual([720, 1280]);
    expect(ready).toHaveBeenCalledExactlyOnceWith(colour);
    expect(texImage2D).toHaveBeenCalledTimes(2);
    expect(drawArrays).toHaveBeenCalledTimes(1);
    expect(publish).toHaveBeenCalledExactlyOnceWith(expect.any(OffscreenCanvas), 0, 0);
    expect(draws.map((context) => context.globalCompositeOperation)).toEqual(["copy", "source-over"]);
    expect(open).toHaveBeenCalledOnce();
    expect(contexts).toHaveLength(0);

    unmount();
    expect(loseContext).not.toHaveBeenCalled();
    firstContext.isContextLost = () => true;
    const [nextColour, nextAlpha] = [...next.container.querySelectorAll("video")];
    decoded(nextColour);
    decoded(nextAlpha);
    fireEvent.loadedData(nextColour);
    expect(open).toHaveBeenCalledTimes(2);
    expect(publish).toHaveBeenCalledTimes(2);
    next.rerender(<MacPetVideo {...props} key="new-action" />);
    await flush();
    expect(open).toHaveBeenCalledTimes(2);
    expect(loseContext).not.toHaveBeenCalled();
    next.unmount();
    await flush();
    expect(loseContext).toHaveBeenCalledTimes(1);
  });
});
