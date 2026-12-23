import { recordingIndexUrl, recordingUrl } from "./media";
import { acquireMediaUrl, needsBlobMedia } from "./mediaBlob";

type RecordingIndex = {
  bytes: number;
  duration: number;
  points: [seconds: number, offset: number][];
};

// WebKitGTK 的普通 blob 播放可能在第一个 MP4 分片结束。用 MediaSource 按关键帧
// 读取，拖动进度条时直接跳到目标片段，长录像也只保留播放位置前后几秒。
function streamRecording(
  video: HTMLVideoElement, src: string, source: MediaSource, index: RecordingIndex, signal: AbortSignal,
) {
  const { bytes, duration, points } = index;
  const buffer = source.addSourceBuffer("video/mp4");
  source.duration = duration;
  let first = 0;
  let next = 0;
  let offset = 0;
  let reading = false;
  let failed = false;
  function fail() {
    if (signal.aborted || failed) return;
    failed = true;
    if (!buffer.updating && source.readyState === "open") source.endOfStream("decode");
  }
  async function pump() {
    if (reading || failed || signal.aborted || buffer.updating || source.readyState === "closed") return;
    reading = true;
    try {
      const now = video.currentTime;
      const before = first > 0 && now < points[first][0] - 0.05;
      if (offset && (before || now >= (points[next + 1]?.[0] ?? Infinity))) {
        // 当前分片尚未读完时，先丢弃解析器中的半个分片，再从关键帧开始。
        if (source.readyState === "open") buffer.abort();
        next = 0;
        while (next + 1 < points.length && points[next + 1][0] <= now) next++;
        first = next;
        offset = points[next][1];
        if (buffer.buffered.length) {
          buffer.remove(0, Infinity);
          return;
        }
      }
      if (next === points.length) {
        if (source.readyState === "open") source.endOfStream();
        return;
      }
      if (first + 1 < next && points[first + 1][0] < now - 5) {
        buffer.remove(0, points[++first][0]);
        return;
      }
      if (next && points[next][0] > now + 6) return;
      const boundary = points[next + 1]?.[1] ?? bytes;
      const end = Math.min(boundary, offset + 1024 * 1024) - 1;
      const response = await fetch(src, { signal, headers: { Range: `bytes=${offset}-${end}` } });
      if (response.status !== 206 || response.headers.get("Content-Range") !== `bytes ${offset}-${end}/${bytes}`) {
        throw new Error("Unexpected video range");
      }
      const chunk = await response.arrayBuffer();
      if (signal.aborted) return;
      if (chunk.byteLength !== end - offset + 1) throw new Error("Incomplete video range");
      offset = end + 1;
      if (offset === boundary) next++;
      buffer.appendBuffer(chunk);
    } catch {
      fail();
    } finally {
      reading = false;
    }
  }
  buffer.addEventListener("error", fail, { signal });
  buffer.addEventListener("updateend", pump, { signal });
  video.addEventListener("timeupdate", pump, { signal });
  video.addEventListener("seeking", pump, { signal });
  void pump();
}

/** Each MediaSource belongs to one video element, including covers and hover previews. */
export function attachRecording(video: HTMLVideoElement, id: string, onReady?: () => void): () => void {
  const src = recordingUrl(id);
  function attach(url: string) {
    video.src = url;
    onReady?.();
  }
  if (!needsBlobMedia(src)) {
    attach(src);
    return () => {};
  }
  const controller = new AbortController();
  const { signal } = controller;
  let release: (() => void) | undefined;
  function ordinaryFile() {
    if (signal.aborted) return;
    const file = acquireMediaUrl(src);
    release = file.release;
    void file.url.then((url) => {
      if (!signal.aborted) attach(url);
    });
  }
  if (typeof MediaSource !== "undefined" && MediaSource.isTypeSupported("video/mp4")) {
    void fetch(recordingIndexUrl(id), { signal })
      .then((response) => response.json() as Promise<RecordingIndex | null>)
      .then((index) => {
        if (signal.aborted) return;
        if (!index?.points.length) return ordinaryFile();
        const source = new MediaSource();
        const url = URL.createObjectURL(source);
        release = () => URL.revokeObjectURL(url);
        source.addEventListener("sourceopen", () => {
          try {
            streamRecording(video, src, source, index, signal);
          } catch {
            URL.revokeObjectURL(url);
            ordinaryFile();
          }
        }, { once: true, signal });
        attach(url);
      }).catch(ordinaryFile);
  } else {
    ordinaryFile();
  }
  return () => {
    controller.abort();
    release?.();
  };
}
