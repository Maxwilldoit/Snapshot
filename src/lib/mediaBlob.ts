import { useEffect, useState } from "react";

/**
 * Linux 的 WebKitGTK（GStreamer）播不了自定义 media:// 协议上的音视频，
 * 报 MEDIA_ERR_SRC_NOT_SUPPORTED；同一份字节换成 blob: 地址就能播。
 * 图片不受影响，macOS（WKWebView）和 Windows（http://media.localhost）也不受影响，
 * 所以只在 Linux 上、只对 media:// 地址绕一道 Blob。
 */
export function needsBlobMedia(src: string): boolean {
  if (!src.startsWith("media:")) return false;
  const agent = typeof navigator === "undefined" ? "" : navigator.userAgent;
  return /Linux/.test(agent) && !/Android/.test(agent);
}

type Entry = { users: number; url: Promise<string>; objectUrl: string | null; controller: AbortController };

let cachedFetch: typeof fetch | null = null;
const entries = new Map<string, Entry>();

function isWebmMedia(src: string, blob: Blob): boolean {
  return /^video\/webm\b/i.test(blob.type) || /(?:^|[./]|%2f)[^/?#]+\.webm(?:$|[?#])/i.test(src);
}

export function readBlobAsDataUrl(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error ?? new Error("Media blob read failed"));
    reader.readAsDataURL(blob);
  });
}

// WebKitGTK 通过 fetch 读取录像时不会自动续取 206。只拼接连续且长度一致的分片，
// 否则一段可解码的开头可能被当成完整录像。保留 Blob 分片，避免再复制整个 ArrayBuffer。
async function fetchMediaBlob(src: string, signal: AbortSignal): Promise<Blob> {
  const parts: Blob[] = [];
  let offset = 0;
  let total: number | undefined;
  for (;;) {
    const response = await fetch(src, {
      signal,
      headers: offset ? { Range: `bytes=${offset}-` } : undefined,
    });
    if (response.status === 200 && !offset) return response.blob();
    if (response.status !== 206) throw new Error(`Unexpected media response: ${response.status}`);
    const range = /^bytes (\d+)-(\d+)\/(\d+)$/i.exec(response.headers.get("Content-Range") ?? "");
    if (!range) throw new Error("Missing media range");
    const [, start, end, size] = range.map(Number);
    total ??= size;
    if (!Number.isSafeInteger(size) || size !== total || start !== offset || end < start || end >= size) {
      throw new Error("Inconsistent media range");
    }
    const part = await response.blob();
    if (part.size !== end - start + 1) throw new Error("Incomplete media range");
    parts.push(part);
    offset = end + 1;
    if (offset === total) return new Blob(parts, { type: parts[0].type });
  }
}

/**
 * 取一个能直接播的地址：Linux WebKitGTK 下 WebM（尤指 >2MB 尾部 Cues 的碰撞动画）走 `blob:`
 * 会触发 `webkitwebsrc` + `queue2` 多段 Range 寻址错位导致 `matroskademux` 报错拒播，
 * 转为 `data:` 地址后由 `GstDataURISrc` 内存直读且保持画布读取同源干净；音效文件仍走 `blob:`。
 * 同一地址共用一份，最后一个用的人松手时释放缓存与对象地址；失败时退回原地址走原有降级。
 */
export function acquireMediaUrl(src: string): { url: Promise<string>; direct: boolean; release: () => void } {
  if (!needsBlobMedia(src)) return { url: Promise.resolve(src), direct: true, release: () => {} };
  if (cachedFetch !== fetch) {
    for (const stale of entries.values()) {
      stale.controller.abort();
      if (stale.objectUrl) URL.revokeObjectURL(stale.objectUrl);
    }
    entries.clear();
    cachedFetch = fetch;
  }
  let entry = entries.get(src);
  if (!entry) {
    const controller = new AbortController();
    const created: Entry = { users: 0, url: Promise.resolve(src), objectUrl: null, controller };
    created.url = fetchMediaBlob(src, controller.signal)
      .then(async (blob) => {
        if (entries.get(src) !== created) return src;
        if (isWebmMedia(src, blob)) {
          const dataUrl = await readBlobAsDataUrl(blob);
          return entries.get(src) === created ? dataUrl : src;
        }
        created.objectUrl = URL.createObjectURL(blob);
        return created.objectUrl;
      })
      .catch(() => {
        // 失败的不缓存，下次再用时重新取
        if (entries.get(src) === created && created.users === 0) entries.delete(src);
        return src;
      });
    entries.set(src, created);
    entry = created;
  }
  const held = entry;
  held.users += 1;
  let released = false;
  return {
    url: held.url,
    direct: false,
    release: () => {
      if (released) return;
      released = true;
      held.users -= 1;
      if (held.users > 0 || entries.get(src) !== held) return;
      entries.delete(src);
      held.controller.abort();
      if (held.objectUrl) URL.revokeObjectURL(held.objectUrl);
    },
  };
}

/** React 版：不需要绕的地址原样返回；需要时先返回 null，Blob 准备好后换成 blob: 地址。 */
export function usePlayableMediaUrl(src: string | null, enabled = true): string | null {
  const wrap = Boolean(src && enabled && needsBlobMedia(src));
  const [resolved, setResolved] = useState<{ src: string; url: string } | null>(null);
  useEffect(() => {
    if (!wrap || !src) return;
    const { url, release } = acquireMediaUrl(src);
    let alive = true;
    void url.then((value) => { if (alive) setResolved({ src, url: value }); });
    return () => {
      alive = false;
      release();
    };
  }, [src, wrap]);
  if (!src) return null;
  if (!wrap) return src;
  return resolved?.src === src ? resolved.url : null;
}
