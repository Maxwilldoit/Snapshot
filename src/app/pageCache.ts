import { useEffect, useState } from "react";
import {
  listClipboardHistory,
  listTrash,
  onClipboardHistoryChanged,
  onTrashAdded,
  type ClipboardAppend,
} from "../lib/backend";
import { createLibraryList } from "../lib/libraryList";
import { CLIPBOARD_TEXT_HEIGHT, TRASH_ROW_HEIGHT } from "../lib/listViewport";
import { clipboardThumbUrl, trashThumbUrl } from "../lib/media";
import type { RecordingMeta } from "../lib/mediaTimeline";
import type { RecordingRecord, SnapshotRecord } from "../types";

export function createPageCache() {
  const clipboard = createLibraryList(listClipboardHistory, (items) =>
    items.slice(0, Math.min(20, Math.ceil(window.innerHeight / CLIPBOARD_TEXT_HEIGHT)))
      .filter((item) => item.kind === "image").map((item) => clipboardThumbUrl(item.id)),
  );
  const trash = createLibraryList(listTrash, (items) =>
    items.slice(0, Math.min(20, Math.ceil(window.innerHeight / TRASH_ROW_HEIGHT)))
      .filter((item) => item.kind === "snapshot").map((item) => trashThumbUrl(item.id)),
  );

  function clipboardChanged(change: ClipboardAppend) {
    const { items } = clipboard.getSnapshot();
    if (!items) return clipboard.invalidate();
    if (items.some((item) => item.id === change.entry.id)) return;
    if (items.length && items[0].createdAt > change.entry.createdAt) return clipboard.invalidate();
    clipboard.replace([change.entry, ...items.slice(0, change.limit - 1)]);
  }

  return {
    history: null as { snapshots: SnapshotRecord[]; recordings: RecordingRecord[] } | null,
    recordingMeta: {} as Record<string, RecordingMeta>,
    clipboard, trash, clipboardChanged,
  };
}

export type PageSessionCache = ReturnType<typeof createPageCache>;

export function usePageCache(ready: boolean, clipboardAvailable: boolean) {
  const [cache] = useState(createPageCache);
  useEffect(() => {
    if (!ready) return;
    // 收藏、置顶及普通截图也会刷新历史，只有归档才需要重新读回收站。
    const pending = onTrashAdded(cache.trash.invalidate);
    const stop = cache.trash.start();
    return () => {
      stop();
      void pending.then((unlisten) => unlisten()).catch(() => {});
    };
  }, [cache, ready]);
  useEffect(() => {
    if (!ready || !clipboardAvailable) return;
    const pending = onClipboardHistoryChanged(cache.clipboardChanged);
    const stop = cache.clipboard.start();
    return () => {
      stop();
      void pending.then((unlisten) => unlisten()).catch(() => {});
    };
  }, [cache, ready, clipboardAvailable]);
  return cache;
}
