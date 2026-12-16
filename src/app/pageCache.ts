import { LITE } from "../lib/edition";
import { useEffect, useState } from "react";
import {
  deleteClipboardHistory,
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

export type LibraryPage = "history" | "clipboard" | "prompts" | "trash";
export type LibraryClearState = { count: number; busy: boolean };

const EMPTY_CLEAR_STATE: LibraryClearState = { count: 0, busy: false };

export function createPageCache() {
  const clipboard = createLibraryList(listClipboardHistory, (items) =>
    items.slice(0, Math.min(20, Math.ceil(window.innerHeight / CLIPBOARD_TEXT_HEIGHT)))
      .filter((item) => item.kind === "image").map((item) => clipboardThumbUrl(item.id)),
  );
  const trash = createLibraryList(listTrash, (items) =>
    items.slice(0, Math.min(20, Math.ceil(window.innerHeight / TRASH_ROW_HEIGHT)))
      .filter((item) => item.kind === "snapshot").map((item) => trashThumbUrl(item.id)),
  );

  const stateListeners = new Set<() => void>();
  const notifyState = () => stateListeners.forEach((listener) => listener());
  let clipboardBusy = false;
  let trashBusy = false;

  const clearStates: Record<LibraryPage, LibraryClearState> = {
    history: EMPTY_CLEAR_STATE,
    clipboard: EMPTY_CLEAR_STATE,
    prompts: EMPTY_CLEAR_STATE,
    trash: EMPTY_CLEAR_STATE,
  };
  const registeredClear: Record<"history" | "prompts", () => Promise<void>> = {
    history: async () => {},
    prompts: async () => {},
  };

  function readClearState(page: LibraryPage, count: number, busy: boolean): LibraryClearState {
    const prev = clearStates[page];
    if (prev.count === count && prev.busy === busy) return prev;
    const next = count === 0 && !busy ? EMPTY_CLEAR_STATE : { count, busy };
    clearStates[page] = next;
    return next;
  }

  function subscribeState(listener: () => void) {
    stateListeners.add(listener);
    const stopClipboard = clipboard.observe(listener);
    const stopTrash = trash.observe(listener);
    return () => {
      stateListeners.delete(listener);
      stopClipboard();
      stopTrash();
    };
  }

  function clipboardChanged(change: ClipboardAppend) {
    const { items } = clipboard.getSnapshot();
    if (!items) return clipboard.invalidate();
    if (items.some((item) => item.id === change.entry.id)) return;
    if (items.length && items[0].createdAt > change.entry.createdAt) return clipboard.invalidate();
    clipboard.replace([change.entry, ...items.slice(0, change.limit - 1)]);
  }

  async function removeClipboard(ids: string[]): Promise<boolean> {
    if (!ids.length || clipboardBusy) return false;
    clipboardBusy = true;
    notifyState();
    try {
      await deleteClipboardHistory(ids);
      // 删除期间可能收到新的复制事件，只从最新列表里移除已提交的 ID。
      const { items: current } = clipboard.getSnapshot();
      const deleted = new Set(ids);
      if (current) clipboard.replace(current.filter((item) => !deleted.has(item.id)));
      else void clipboard.invalidate();
      return true;
    } finally {
      clipboardBusy = false;
      notifyState();
    }
  }

  const cache = {
    history: null as { snapshots: SnapshotRecord[]; recordings: RecordingRecord[] } | null,
    recordingMeta: {} as Record<string, RecordingMeta>,
    clipboard,
    trash,
    clipboardChanged,
    subscribeState,
    isClipboardBusy: () => clipboardBusy,
    isTrashBusy: () => trashBusy,
    removeClipboard,
    async runTrash(operation: () => Promise<void>): Promise<boolean> {
      if (trashBusy) return false;
      trashBusy = true;
      notifyState();
      try {
        await operation();
        cache.history = null;
        return true;
      } finally {
        await trash.invalidate();
        trashBusy = false;
        notifyState();
      }
    },
    setClearSource(page: "history" | "prompts", count: number, busy: boolean, clear: () => Promise<void>) {
      registeredClear[page] = clear;
      const prev = clearStates[page];
      if (readClearState(page, count, busy) !== prev) notifyState();
    },
    resetClearSource(page: "history" | "prompts") {
      registeredClear[page] = async () => {};
      if (clearStates[page] !== EMPTY_CLEAR_STATE) {
        clearStates[page] = EMPTY_CLEAR_STATE;
        notifyState();
      }
    },
    getClearState(page: LibraryPage | null): LibraryClearState {
      if (!page) return EMPTY_CLEAR_STATE;
      if (page === "history" || page === "prompts") return clearStates[page];
      if (page === "clipboard") {
        const snap = clipboard.getSnapshot();
        return readClearState("clipboard", snap.error ? 0 : (snap.items?.length ?? 0), clipboardBusy);
      }
      const snap = trash.getSnapshot();
      return readClearState("trash", snap.error ? 0 : (snap.items?.length ?? 0), trashBusy);
    },
    clearRegistered: (page: "history" | "prompts") => registeredClear[page](),
  };

  return cache;
}

export type PageSessionCache = ReturnType<typeof createPageCache>;

export function usePageCache(ready: boolean, clipboardAvailable: boolean) {
  const [cache] = useState(createPageCache);
  useEffect(() => {
    if (!ready) return;
    // 收藏、置顶及普通截图也会刷新历史，只有归档才需要重新读回收站。
    const pending = onTrashAdded(cache.trash.invalidate);
    const stop = LITE ? null : cache.trash.start();
    return () => {
      stop?.();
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
