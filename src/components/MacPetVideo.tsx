import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { attachMacPetVideo } from "../lib/macPetVideoSource";
import { applyPetAlpha, registerPetAlpha } from "../lib/petVideoAlpha";
import type { PetMediaProps } from "./PetMedia";

const interrupted = (error: unknown) => error instanceof DOMException && error.name === "AbortError";

type PetVideoCompositor = {
  draw: (colour: HTMLVideoElement, alpha: HTMLVideoElement, width: number, height: number) => void;
  dispose: () => void;
};

const VERTEX_SHADER_SOURCE = `
attribute vec2 a_pos;
varying vec2 v_uv;
void main() {
  v_uv = vec2(a_pos.x * 0.5 + 0.5, 0.5 - a_pos.y * 0.5);
  gl_Position = vec4(a_pos, 0.0, 1.0);
}
`;

const FRAGMENT_SHADER_SOURCE = `
precision mediump float;
varying vec2 v_uv;
uniform sampler2D u_colour;
uniform sampler2D u_mask;
void main() {
  vec4 c = texture2D(u_colour, v_uv);
  float a = texture2D(u_mask, v_uv).r;
  gl_FragColor = vec4(c.rgb * a, a);
}
`;

function compileShader(gl: WebGLRenderingContext, type: number, source: string): WebGLShader | null {
  const shader = gl.createShader(type);
  if (!shader) return null;
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    gl.deleteShader(shader);
    return null;
  }
  return shader;
}

function createTexture(gl: WebGLRenderingContext, unit: number): WebGLTexture | null {
  const texture = gl.createTexture();
  if (!texture) return null;
  gl.activeTexture(unit);
  gl.bindTexture(gl.TEXTURE_2D, texture);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  return texture;
}

function createWebGLCompositor() {
  if (typeof OffscreenCanvas === "undefined" || typeof WebGLRenderingContext === "undefined") return null;
  const canvas = new OffscreenCanvas(1, 1);
  let raw: WebGLRenderingContext | null;
  try {
    raw = canvas.getContext("webgl", {
      alpha: true,
      premultipliedAlpha: true,
      antialias: false,
      depth: false,
      stencil: false,
      powerPreference: "low-power",
    });
  } catch {
    return null;
  }
  if (!(raw instanceof WebGLRenderingContext)) return null;
  const gl = raw;

  const vs = compileShader(gl, gl.VERTEX_SHADER, VERTEX_SHADER_SOURCE);
  const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAGMENT_SHADER_SOURCE);
  const program = gl.createProgram();
  if (!vs || !fs || !program) {
    if (vs) gl.deleteShader(vs);
    if (fs) gl.deleteShader(fs);
    if (program) gl.deleteProgram(program);
    return null;
  }
  gl.attachShader(program, vs);
  gl.attachShader(program, fs);
  gl.linkProgram(program);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    gl.deleteProgram(program);
    return null;
  }

  const quad = gl.createBuffer();
  const colourTex = createTexture(gl, gl.TEXTURE0);
  const maskTex = createTexture(gl, gl.TEXTURE1);
  if (!quad || !colourTex || !maskTex) {
    if (quad) gl.deleteBuffer(quad);
    if (colourTex) gl.deleteTexture(colourTex);
    if (maskTex) gl.deleteTexture(maskTex);
    gl.deleteProgram(program);
    return null;
  }

  gl.useProgram(program);
  gl.disable(gl.BLEND);
  gl.disable(gl.DEPTH_TEST);
  gl.bindBuffer(gl.ARRAY_BUFFER, quad);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  const posLoc = gl.getAttribLocation(program, "a_pos");
  gl.enableVertexAttribArray(posLoc);
  gl.vertexAttribPointer(posLoc, 2, gl.FLOAT, false, 0, 0);
  gl.uniform1i(gl.getUniformLocation(program, "u_colour"), 0);
  gl.uniform1i(gl.getUniformLocation(program, "u_mask"), 1);

  return {
    lost: () => gl.isContextLost(),
    draw(colour: HTMLVideoElement, alpha: HTMLVideoElement, width: number, height: number) {
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, colourTex);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, colour);
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, maskTex);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, alpha);
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width;
        canvas.height = height;
      }
      gl.viewport(0, 0, width, height);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      return canvas;
    },
    dispose() {
      if (!gl.isContextLost()) {
        gl.deleteTexture(colourTex);
        gl.deleteTexture(maskTex);
        gl.deleteBuffer(quad);
        gl.deleteProgram(program);
        gl.getExtension("WEBGL_lose_context")?.loseContext();
      }
    },
  };
}

// One GPU context per WebView. WebKit evicts older contexts during rapid action
// switches, including preloaded hits. Each layer keeps its last complete bitmap.
let gpu: ReturnType<typeof createWebGLCompositor> = null;
let layers = 0;

function createCompositor(canvas: HTMLCanvasElement): PetVideoCompositor | null {
  gpu ??= createWebGLCompositor();
  if (!gpu) return createCanvas2DCompositor(canvas);
  const display = canvas.getContext("2d");
  if (!display) {
    if (!layers) {
      gpu.dispose();
      gpu = null;
    }
    return createCanvas2DCompositor(canvas);
  }
  layers++;
  return {
    draw(colour, alpha, width, height) {
      if (gpu?.lost()) gpu = createWebGLCompositor();
      if (!gpu) throw new Error("Pet WebGL context unavailable");
      const frame = gpu.draw(colour, alpha, width, height);
      // Keep the source aspect ratio even for portrait and square clips.
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width;
        canvas.height = height;
      }
      // Copy the completed WebGL frame in one draw. Transparent pixels must
      // replace the previous pose, and fading layers retain their own frame.
      display.globalCompositeOperation = "copy";
      display.drawImage(frame, 0, 0);
    },
    dispose() {
      // A keyed preview replacement mounts in the same React commit.
      if (--layers === 0) queueMicrotask(() => {
        if (layers) return;
        gpu?.dispose();
        gpu = null;
      });
    },
  };
}

function createCanvas2DCompositor(canvas: HTMLCanvasElement): PetVideoCompositor | null {
  const buffer = document.createElement("canvas");
  const mask = document.createElement("canvas");
  const display = canvas.getContext("2d");
  const context = buffer.getContext("2d", { willReadFrequently: true });
  const maskContext = mask.getContext("2d", { willReadFrequently: true });
  if (!display || !context || !maskContext) return null;
  return {
    draw(colour, alpha, width, height) {
      if (buffer.width !== width || buffer.height !== height) {
        buffer.width = mask.width = width;
        buffer.height = mask.height = height;
      }
      context.clearRect(0, 0, width, height);
      context.drawImage(colour, 0, 0, width, height);
      maskContext.drawImage(alpha, 0, 0, width, height);
      const pixels = context.getImageData(0, 0, width, height);
      applyPetAlpha(pixels.data, maskContext.getImageData(0, 0, width, height).data);
      // Never expose the cleared canvas or WebKit's opaque colour plane.
      // All readback/compositing happens offscreen; publish only a complete
      // RGBA frame, keeping the last good display if a decoder is between frames.
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width;
        canvas.height = height;
      }
      display.putImageData(pixels, 0, 0);
    },
    dispose() {
      buffer.width = buffer.height = 0;
      mask.width = mask.height = 0;
    },
  };
}

/** Keep the real video as the playback clock; only its pixels need a WebKit fallback. */
export function MacPetVideo({
  src, alphaSrc, className, style, hidden, videoMode = "normal", alt, playing = true, loop = true, onReady, onEnded, onError,
}: PetMediaProps & { src: string; alphaSrc: string }) {
  const colourRef = useRef<HTMLVideoElement>(null);
  const alphaRef = useRef<HTMLVideoElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  // A keyed layer keeps its original source through activation and fade-out.
  const [mode, setMode] = useState(videoMode);
  const active = !hidden && playing;
  const playback = useRef({ active, onReady, onError });
  playback.current = { active, onReady, onError };
  const [opaque, setOpaque] = useState(false);
  const [preloading, setPreloading] = useState(!active);

  useLayoutEffect(() => {
    const colour = colourRef.current;
    const alpha = alphaRef.current;
    const canvas = canvasRef.current;
    if (!colour || !alpha || !canvas) return;
    const compositor = createCompositor(canvas);
    if (!compositor) { playback.current.onError?.(); return; }
    const unregister = registerPetAlpha(colour, canvas);
    let disposed = false;
    let nativeOnly = false;
    let reported = false;
    let frame: number | null = null;
    let pendingColour: number | undefined;
    let pendingAlpha: number | undefined;
    const waitingForPair = () => pendingColour !== undefined || pendingAlpha !== undefined;
    let animation: number | null = null;
    let lastDraw = -Infinity;
    let lastAlphaSeekAt = -Infinity;

    const resetAlphaRate = () => {
      const baseRate = colour.playbackRate || 1;
      if (Math.abs((alpha.playbackRate || 1) - baseRate) > 0.005) {
        alpha.playbackRate = baseRate;
      }
    };
    const ready = () => {
      if (reported || disposed || !colour.videoWidth || !colour.videoHeight) return;
      reported = true;
      setPreloading(false);
      playback.current.onReady?.(colour);
    };
    const fail = (error?: unknown) => { if (!disposed && !interrupted(error)) playback.current.onError?.(); };
    const draw = () => {
      if (disposed || colour.readyState < 2) return;
      // Hidden preloads/thumbnails still need their first frame. Once ready,
      // retain it while paused: a fading-out clip must not loop or repaint when
      // a late seek/frame callback arrives from either decoder.
      if (reported && !playback.current.active) return;
      if (nativeOnly) { ready(); return; }
      if (waitingForPair() || alpha.readyState < 2 || colour.seeking || alpha.seeking) return;
      const drift = colour.currentTime - alpha.currentTime;
      const absDrift = Math.abs(drift);
      if (colour.paused) {
        // Never combine a newly sought paused colour frame with an old opacity frame.
        if (absDrift > 0.08) {
          resetAlphaRate();
          alpha.currentTime = colour.currentTime;
          return;
        }
      } else {
        // Remuxed alpha WebMs omit Cues; mid-stream hard seeks stall decoding and
        // cause colour to outrun alpha again in a seek-chase loop. Catch up smoothly
        // via playbackRate during active playback, and only hard-seek on loop wrap
        // to t≈0 (Cluster 0 keyframe) or large discontinuities with a cooldown.
        const wrappedToStart = colour.currentTime < 0.25 && alpha.currentTime > colour.currentTime + 0.35;
        if (wrappedToStart) {
          resetAlphaRate();
          lastAlphaSeekAt = performance.now();
          alpha.currentTime = colour.currentTime;
          return;
        }
        if (absDrift > 0.45) {
          const now = performance.now();
          if (now - lastAlphaSeekAt >= 350) {
            resetAlphaRate();
            lastAlphaSeekAt = now;
            alpha.currentTime = colour.currentTime;
            return;
          }
        } else if (absDrift > 0.025) {
          const baseRate = colour.playbackRate || 1;
          const nextRate = Math.min(1.25, Math.max(0.75, baseRate + drift * 1.2));
          if (Math.abs((alpha.playbackRate || 1) - nextRate) > 0.01) {
            alpha.playbackRate = nextRate;
          }
        } else {
          resetAlphaRate();
        }
      }
      const { videoWidth: width, videoHeight: height } = colour;
      if (!(width > 0 && height > 0) || width !== alpha.videoWidth || height !== alpha.videoHeight) return;
      try {
        compositor.draw(colour, alpha, width, height);
        ready();
      } catch (error) {
        if (!(error instanceof DOMException && error.name === "InvalidStateError")) fail(error);
      }
    };
    const schedule = () => {
      if (disposed || nativeOnly || waitingForPair() || colour.paused || frame !== null || animation !== null) return;
      if (typeof colour.requestVideoFrameCallback === "function") {
        frame = colour.requestVideoFrameCallback(() => { frame = null; draw(); schedule(); });
      } else {
        animation = requestAnimationFrame((now) => {
          animation = null;
          if (now - lastDraw >= 1000 / 30) { lastDraw = now; draw(); }
          schedule();
        });
      }
    };
    const sync = (forceSeek = false) => {
      if (disposed) return;
      if (nativeOnly) { draw(); return; }
      const absDrift = Math.abs(colour.currentTime - alpha.currentTime);
      if (alpha.readyState >= 1 && (forceSeek ? absDrift > 0.02 : (colour.paused && absDrift > 0.02) || absDrift > 0.45)) {
        resetAlphaRate();
        lastAlphaSeekAt = performance.now();
        alpha.currentTime = colour.currentTime;
      }
      if (colour.paused) {
        resetAlphaRate();
        alpha.pause();
      } else if (alpha.paused) {
        void alpha.play().catch(fail);
      }
      draw();
      schedule();
    };
    // On resume WebKit may report readyState 4 while either decoder still
    // has no pixels. Keep the previous canvas until both frames are available.
    const waitForPair = () => {
      if (nativeOnly || waitingForPair()) return;
      pendingColour = colour.requestVideoFrameCallback?.(() => { pendingColour = undefined; draw(); schedule(); });
      pendingAlpha = alpha.requestVideoFrameCallback?.(() => { pendingAlpha = undefined; draw(); schedule(); });
    };
    const play = () => { waitForPair(); sync(); };
    const syncPlayback = () => sync(false);
    const syncSeek = () => sync(true);
    const nativeFallback = () => {
      // A regular, opaque WebM legitimately has no BlockAdditional plane.
      nativeOnly = true;
      unregister();
      alpha.pause();
      setOpaque(true);
      if (colour.readyState >= 2) ready();
    };
    const loaded = () => {
      syncPlayback();
      if (playback.current.active && colour.paused) void colour.play().catch(fail);
    };
    const listeners: Array<[EventTarget, string, () => void]> = [
      [colour, "loadeddata", loaded], [alpha, "loadeddata", syncPlayback],
      [colour, "play", play], [colour, "pause", syncPlayback],
      [colour, "seeking", syncSeek], [colour, "seeked", syncSeek], [alpha, "seeked", draw],
      // WebKit can publish the dimensions just after loadeddata, even for paused previews.
      [colour, "resize", draw], [alpha, "resize", draw],
    ];
    for (const [target, event, listener] of listeners) target.addEventListener(event, listener);
    waitForPair();
    const load = (video: HTMLVideoElement, url: string, onFailure: () => void) =>
      attachMacPetVideo(video, url, (reason) => {
        // Fall back as a pair for large clips or native decode errors. A missing
        // alpha request still selects ordinary opaque playback.
        if (!reported && reason === "native") setMode("normal");
        else onFailure();
      }, mode);
    const releaseColour = load(colour, src, fail);
    const releaseAlpha = load(alpha, alphaSrc, nativeFallback);
    return () => {
      disposed = true;
      unregister();
      compositor.dispose();
      // The outgoing layer has finished fading. Release its bitmap even if
      // WebKit keeps the detached canvas alive until a later collection.
      canvas.width = canvas.height = 0;
      for (const [target, event, listener] of listeners) target.removeEventListener(event, listener);
      if (pendingColour !== undefined) colour.cancelVideoFrameCallback(pendingColour);
      if (pendingAlpha !== undefined) alpha.cancelVideoFrameCallback(pendingAlpha);
      if (frame !== null) colour.cancelVideoFrameCallback(frame);
      if (animation !== null) cancelAnimationFrame(animation);
      releaseAlpha();
      releaseColour();
    };
  }, [src, alphaSrc, mode]);

  useEffect(() => {
    const video = colourRef.current;
    const alpha = alphaRef.current;
    if (!video) return;
    let cancelled = false;
    if (!active) {
      if (!video.paused) video.pause();
      if (alpha && !alpha.paused) alpha.pause();
    } else if ((video.srcObject || video.getAttribute("src")) && (loop || !video.ended)) {
      void video.play().catch((error) => {
        if (!cancelled && !interrupted(error)) playback.current.onError?.();
      });
      if (!opaque && alpha && (alpha.srcObject || alpha.getAttribute("src")) && (loop || !alpha.ended)) {
        void alpha.play().catch(() => {});
      }
    }
    return () => { cancelled = true; };
  }, [active, loop, opaque]);

  // Native WebM needs a rendered layer for video frame callbacks. Both planes
  // stay transparent until the canvas is ready. MSE needs display:none instead.
  const nativePreload = preloading && mode === "automatic" && !opaque;
  const preloadStyle = preloading && !nativePreload ? { display: "none" } : undefined;
  return <>
    <video
      ref={colourRef}
      className={[className, !opaque && "pet-alpha-colour"].filter(Boolean).join(" ")}
      style={preloadStyle ?? style}
      crossOrigin="anonymous"
      muted loop={loop} playsInline preload="auto"
      disablePictureInPicture disableRemotePlayback
      hidden={hidden && !nativePreload} aria-label={alt || undefined}
      onEnded={(event) => onEnded?.(event.currentTarget)}
    />
    <video
      ref={alphaRef} className="pet-alpha-mask" style={preloadStyle}
      crossOrigin="anonymous" muted loop={loop} playsInline preload="auto"
      disablePictureInPicture disableRemotePlayback aria-hidden="true"
    />
    <canvas ref={canvasRef} className={className} style={style} hidden={hidden || opaque} aria-hidden="true" />
  </>;
}
