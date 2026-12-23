import { attachRecording } from "./recordingPlayback";
import type { RecordingMeta } from "./mediaTimeline";

type Cover = RecordingMeta & { blob: Blob };
type Job = { id: string; cancel?: () => void; listeners: Set<(cover: Cover | null) => void> };

// Only one off-DOM video may read a frame. Keep compressed covers, never video elements or decoded canvases.
const cache = new Map<string, Cover>();
const pending = new Map<string, Job>();
let decoding = false;
let bytes = 0;

export function clearRecordingCovers() {
  cache.clear();
  bytes = 0;
}

function pump() {
  if (decoding) return;
  const entry = pending.entries().next().value;
  if (!entry) return;
  const [key, job] = entry;
  const video = document.createElement("video");
  let release: (() => void) | undefined;
  const finish = (cover: Cover | null) => {
    if (pending.get(key) !== job) return;
    pending.delete(key);
    window.clearTimeout(timeout);
    video.onloadeddata = video.onerror = null;
    release?.();
    video.removeAttribute("src");
    video.load();
    decoding = false;
    if (cover) {
      cache.set(key, cover);
      bytes += cover.blob.size;
      while (cache.size > 96 || bytes > 8 * 1024 * 1024) {
        const oldest = cache.keys().next().value!;
        bytes -= cache.get(oldest)!.blob.size;
        cache.delete(oldest);
      }
    }
    queueMicrotask(pump);
    for (const listener of job.listeners) listener(cover);
  };
  decoding = true;
  job.cancel = () => finish(null);
  const timeout = window.setTimeout(job.cancel, 8000);
  video.crossOrigin = "anonymous";
  video.muted = video.playsInline = true;
  video.preload = "auto";
  video.onerror = job.cancel;
  video.onloadeddata = () => {
    const { videoWidth: width, videoHeight: height, duration } = video;
    if (!width || !height) return finish(null);
    const scale = Math.min(1, 480 / width, 320 / height);
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(width * scale));
    canvas.height = Math.max(1, Math.round(height * scale));
    const context = canvas.getContext("2d");
    if (!context) return finish(null);
    try {
      context.drawImage(video, 0, 0, canvas.width, canvas.height);
      const durationMs = Number.isFinite(duration) ? Math.round(duration * 1000) : 0;
      canvas.toBlob((blob) => finish(blob && { blob, width, height, durationMs }), "image/jpeg", 0.82);
    } catch {
      finish(null);
    }
  };
  release = attachRecording(video, job.id);
}

export function requestRecordingCover(key: string, id: string, listener: (cover: Cover | null) => void) {
  const cached = cache.get(key);
  if (cached) {
    cache.delete(key);
    cache.set(key, cached);
    listener(cached);
    return () => {};
  }
  const job: Job = pending.get(key) ?? { id, listeners: new Set() };
  job.listeners.add(listener);
  pending.set(key, job);
  queueMicrotask(pump);
  return () => {
    job.listeners.delete(listener);
    if (job.listeners.size || pending.get(key) !== job) return;
    if (job.cancel) job.cancel();
    else pending.delete(key);
  };
}
