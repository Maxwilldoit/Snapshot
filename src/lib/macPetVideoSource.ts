import { readBlobAsDataUrl } from "./mediaBlob";

const WEBM = "video/webm";
const CACHE_LIMIT = 48;
type VideoData = ArrayBuffer | string;
const cache = new Map<string, Promise<VideoData>>();
let cachedFetch: typeof fetch | null = null;

// Share in-flight requests and the bytes, never the decoder or its playback position.
function videoData(url: string) {
  if (cachedFetch !== fetch) {
    cachedFetch = fetch;
    cache.clear();
  }
  const existing = cache.get(url);
  if (existing) {
    cache.delete(url);
    cache.set(url, existing);
    return existing;
  }
  const pending = fetch(url).then(async (response) => {
    if (!response.ok) throw new Error(`Pet video: ${response.status}`);
    if (typeof MediaSource !== "undefined" && MediaSource.isTypeSupported(WEBM)) {
      return response.arrayBuffer();
    }
    return readBlobAsDataUrl(await response.blob());
  }).catch((error) => {
    if (cache.get(url) === pending) cache.delete(url);
    throw error;
  });
  if (cache.size >= CACHE_LIMIT) {
    const oldest = cache.keys().next().value;
    if (oldest !== undefined) cache.delete(oldest);
  }
  cache.set(url, pending);
  return pending;
}

export function preloadMacPetVideoData(src: string, alphaSrc: string) {
  void videoData(src).catch(() => {});
  void videoData(alphaSrc).catch(() => {});
}

// WKWebView taints plain media: and blob: videos on tauri://. MediaSource keeps
// both planes readable by WebGL without shipping a multi-MB data URL to AppKit
// on every playback change. Older WebKit or unsupported files use a data URL.
export function attachMacPetVideo(video: HTMLVideoElement, url: string, onError: () => void) {
  let disposed = false;
  let release: (() => void) | undefined;
  const fail = () => { if (!disposed) onError(); };
  const attach = (data: VideoData) => {
    if (disposed) return;
    if (typeof data === "string") {
      video.onerror = fail;
      video.src = data;
      return;
    }

    const source = new MediaSource();
    let buffer: SourceBuffer | undefined;
    release = () => {
      source.onsourceopen = null;
      if (buffer) buffer.onupdateend = null;
      video.srcObject = null;
      release = undefined;
    };
    const fallback = () => {
      if (!release) return;
      video.onerror = null;
      release();
      void readBlobAsDataUrl(new Blob([data], { type: WEBM })).then(attach, fail);
    };
    // WebKit can terminate the page if an action was detached during a load.
    const connected = () => video.isConnected && video.srcObject === source && source.readyState === "open";
    source.onsourceopen = () => {
      source.onsourceopen = null;
      if (!connected()) return;
      try {
        buffer = source.addSourceBuffer(WEBM);
        buffer.onupdateend = () => {
          if (connected()) source.endOfStream();
        };
        buffer.appendBuffer(data);
      } catch {
        fallback();
      }
    };
    video.onerror = fallback;
    try {
      video.srcObject = source;
    } catch {
      fallback();
    }
  };
  void videoData(url).then(attach).catch(fail);
  return () => {
    disposed = true;
    video.onerror = null;
    release?.();
    video.pause();
    video.removeAttribute("src");
    video.load();
  };
}
