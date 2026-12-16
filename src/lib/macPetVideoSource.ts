import { readBlobAsDataUrl } from "./mediaBlob";

const WEBM = "video/webm";
const CACHE_LIMIT = 48;
// A few long clips can dwarf an entire ordinary action set. Limit retained
// bytes as well as entries. Mounted players keep their own live sources.
const CACHE_BYTES = 16 * 1024 * 1024;
const PREROLL_BYTES = 256 * 1024;
type VideoData = ArrayBuffer | string;
type CachedVideo = { pending: Promise<VideoData>; bytes: number };
const cache = new Map<string, CachedVideo>();
let cachedFetch: typeof fetch | null = null;

export function clearPetVideoData() {
  cache.clear();
}

function rememberSize(url: string, entry: CachedVideo, data: VideoData) {
  if (cache.get(url) !== entry) return;
  // Data URLs are ASCII, but a JS engine may store two bytes per character.
  entry.bytes = typeof data === "string" ? data.length * 2 : data.byteLength;
  if (entry.bytes > CACHE_BYTES) {
    cache.delete(url);
    return;
  }
  let bytes = 0;
  for (const value of cache.values()) bytes += value.bytes;
  for (const [key, value] of cache) {
    if (bytes <= CACHE_BYTES) break;
    if (!value.bytes) continue; // Keep sharing requests that are still in flight.
    cache.delete(key);
    bytes -= value.bytes;
  }
}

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
    return existing.pending;
  }
  const pending = fetch(url).then(async (response) => {
    if (!response.ok) throw new Error(`Pet video: ${response.status}`);
    if (typeof MediaSource !== "undefined" && MediaSource.isTypeSupported(WEBM)) {
      return response.arrayBuffer();
    }
    return readBlobAsDataUrl(await response.blob());
  });
  if (cache.size >= CACHE_LIMIT) {
    const oldest = cache.keys().next().value;
    if (oldest !== undefined) cache.delete(oldest);
  }
  const entry = { pending, bytes: 0 };
  cache.set(url, entry);
  void pending.then(
    (data) => rememberSize(url, entry, data),
    () => { if (cache.get(url) === entry) cache.delete(url); },
  );
  return pending;
}

export function preloadMacPetVideoData(src: string, alphaSrc: string) {
  void videoData(src).catch(() => {});
  void videoData(alphaSrc).catch(() => {});
}

// WKWebView taints plain media: and blob: videos on tauri://. MediaSource keeps
// both planes readable by WebGL without shipping a multi-MB data URL to AppKit
// on every playback change. Older WebKit or unsupported files use a data URL.
export function attachMacPetVideo(video: HTMLVideoElement, url: string, onError: () => void, standby: boolean) {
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
    let remaining: Uint8Array<ArrayBuffer> | undefined;
    let checkFirstFrame: number | undefined;
    release = () => {
      window.clearTimeout(checkFirstFrame);
      video.removeEventListener("play", appendRest);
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
    // A standby hit needs its first composited frame immediately. Keep the tail
    // in the shared byte cache until play, without a second fetch or decoder.
    function appendRest() {
      if (!remaining || !buffer || buffer.updating || !connected()) return;
      const tail = remaining;
      remaining = undefined;
      window.clearTimeout(checkFirstFrame);
      video.removeEventListener("play", appendRest);
      try {
        buffer.appendBuffer(tail);
      } catch {
        fallback();
      }
    }
    source.onsourceopen = () => {
      source.onsourceopen = null;
      if (!connected()) return;
      try {
        buffer = source.addSourceBuffer(WEBM);
        buffer.onupdateend = () => {
          if (!connected() || !buffer) return;
          if (!remaining) {
            source.endOfStream();
            return;
          }
          // A large keyframe or sparse timestamps can leave too little playable
          // data. Finish buffering immediately in that case or if play raced us.
          const ranges = buffer.buffered;
          if (!video.paused || !ranges.length || ranges.start(0) > 0.05 || ranges.end(0) < 0.5) {
            appendRest();
          } else {
            checkFirstFrame = window.setTimeout(() => {
              if (video.readyState < 2) appendRest();
            }, 500);
          }
        };
        if (standby && video.paused && data.byteLength > 2 * PREROLL_BYTES) {
          remaining = new Uint8Array(data, PREROLL_BYTES);
          video.addEventListener("play", appendRest);
          buffer.appendBuffer(new Uint8Array(data, 0, PREROLL_BYTES));
        } else {
          buffer.appendBuffer(data);
        }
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
