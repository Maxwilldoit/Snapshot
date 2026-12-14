import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { PointerEvent } from "react";
import { Film, ImageIcon, RotateCcw, Trash2 } from "lucide-react";
import { Toolbar } from "../app/Shell";
import { errorText, useApp } from "../app/context";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { HoverPreview } from "../components/HoverPreview";
import { useImagePreview } from "../hooks/useImagePreview";
import { useInitialThumbnails } from "../hooks/useInitialThumbnails";
import { useListViewport } from "../hooks/useListViewport";
import { LoadingState } from "../components/LoadingState";
import { purgeTrash, restoreTrash } from "../lib/backend";
import { formatBytes, formatCalendarDate, formatClock } from "../lib/format";
import { useI18n } from "../lib/i18n";
import { trashThumbUrl } from "../lib/media";
import { TRASH_ROW_HEIGHT } from "../lib/listViewport";

const SWIPE_THRESHOLD = 38;

type Swipe = {
  row: HTMLLIElement;
  id: number;
  x: number;
  y: number;
  horizontal: boolean;
};

export function TrashPage() {
  const { notify, pageCache } = useApp();
  const { t, language } = useI18n();
  const { trash } = pageCache;
  const { items: entries, error } = useSyncExternalStore(trash.subscribe, trash.getSnapshot);
  const [pending, setPending] = useState<string[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [openId, setOpenId] = useState<string | null>(null);
  const swipe = useRef<Swipe | null>(null);
  const { hoverAnchor, handleHoverStart, handleHoverEnd, dismissHover, onPreviewScroll } = useImagePreview("trash-image");
  const focusTarget = useRef<HTMLDivElement>(null);
  const dialogTrigger = useRef<HTMLButtonElement>(null);
  const count = entries?.length ?? 0;
  const { top, bottom, virtualized, syncScroll } = useListViewport(focusTarget, count);
  const start = virtualized ? Math.max(0, Math.floor(top / TRASH_ROW_HEIGHT)) : 0;
  const end = virtualized ? Math.ceil(bottom / TRASH_ROW_HEIGHT) : count;
  useInitialThumbnails(focusTarget, count > 0 && !error);

  useLayoutEffect(dismissHover, [entries, dismissHover]);
  useEffect(() => {
    if (error) notify(errorText(error), "error");
  }, [error, notify]);

  useEffect(() => {
    const viewport = focusTarget.current;
    if (!viewport || busy || pending) return;
    let last: { row: HTMLElement; time: number; delta: number } | null = null;
    function onWheel(event: WheelEvent) {
      if (event.ctrlKey || Math.abs(event.deltaX) <= Math.abs(event.deltaY) * 1.3) return;
      const row = event.target instanceof Element ? event.target.closest<HTMLElement>(".trash-row") : null;
      const id = row?.dataset.trashId;
      if (!row || !id) return;
      if (event.cancelable) event.preventDefault();
      const delta = event.deltaX * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 48 : 1);
      const previous = last?.row === row && event.timeStamp - last.time < 180 && Math.sign(last.delta) === Math.sign(delta) ? last.delta : 0;
      last = { row, time: event.timeStamp, delta: previous + delta };
      if (Math.abs(last.delta) < SWIPE_THRESHOLD) return;
      dismissHover();
      // Positive horizontal scroll moves the content to the left.
      setOpenId((current) => delta > 0 ? id : current === id ? null : current);
      last = null;
    }
    viewport.addEventListener("wheel", onWheel, { passive: false });
    return () => viewport.removeEventListener("wheel", onWheel);
  }, [busy, pending, dismissHover]);

  const clearSwipe = useCallback(() => {
    const state = swipe.current;
    if (!state) return;
    swipe.current = null;
    delete state.row.dataset.dragging;
    state.row.style.removeProperty("--trash-drag-offset");
  }, []);

  const perform = useCallback(async (operation: () => Promise<void>, message?: string) => {
    dismissHover();
    setOpenId(null);
    setBusy(true);
    try {
      await operation();
      pageCache.history = null;
      if (message) notify(message);
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      await trash.invalidate();
      setBusy(false);
      setPending(null);
      focusTarget.current?.focus();
    }
  }, [dismissHover, notify, pageCache, trash]);

  const confirm = useCallback((ids: string[], trigger: HTMLButtonElement) => {
    dismissHover();
    dialogTrigger.current = trigger;
    setPending(ids);
  }, [dismissHover]);

  function cancel() {
    if (busy) return;
    setPending(null);
    dialogTrigger.current?.focus();
  }

  // 切换预览时复用现有列表，避免逐行重建缩略图地址。
  const rows = useMemo(() => entries?.slice(start, end).map((entry, index) => {
    const { record } = entry;
    const thumb = entry.kind === "snapshot"
      ? { id: entry.id, width: entry.record.width, height: entry.record.height, src: trashThumbUrl(entry.id) }
      : null;
    const open = openId === entry.id;
    function toggleActions(next: boolean) {
      dismissHover();
      setOpenId(next ? entry.id : null);
    }
    function preview(node: HTMLElement, pointerX?: number) {
      if (!thumb || busy || open || swipe.current?.horizontal) return;
      handleHoverStart(thumb, node, pointerX);
    }
    function moveSwipe(event: PointerEvent<HTMLLIElement>) {
      const state = swipe.current;
      if (!state || state.row !== event.currentTarget || event.pointerId !== state.id) return;
      const dx = event.clientX - state.x;
      const dy = event.clientY - state.y;
      if (!state.horizontal) {
        if (Math.abs(dy) > 8 && Math.abs(dy) >= Math.abs(dx)) return clearSwipe();
        if (Math.abs(dx) <= 8 || Math.abs(dx) < 1.3 * Math.abs(dy)) return;
        if ((!open && dx > 0) || (open && dx < 0)) return clearSwipe();
        state.horizontal = true;
        dismissHover();
        state.row.setPointerCapture?.(state.id);
        state.row.dataset.dragging = "";
      }
      state.row.style.setProperty("--trash-drag-offset", `${-dx}px`);
    }
    return (
      <li
        className="trash-row"
        key={entry.id}
        data-trash-id={entry.id}
        data-actions-open={open}
        tabIndex={busy ? -1 : 0}
        aria-keyshortcuts="ArrowLeft Enter Space ArrowRight Escape"
        aria-description={t("左滑或按左方向键显示操作")}
        aria-posinset={start + index + 1}
        aria-setsize={count}
        style={virtualized ? { height: TRASH_ROW_HEIGHT, marginTop: index === 0 ? start * TRASH_ROW_HEIGHT : 0 } : undefined}
        onPointerDown={(event) => {
          if (busy || pending || !event.isPrimary || event.button !== 0 || (event.target as Element).closest("button")) return;
          clearSwipe();
          swipe.current = { row: event.currentTarget, id: event.pointerId, x: event.clientX, y: event.clientY, horizontal: false };
        }}
        onPointerMove={moveSwipe}
        onPointerUp={(event) => {
          const state = swipe.current;
          if (!state || state.row !== event.currentTarget || state.id !== event.pointerId) return;
          const dx = event.clientX - state.x;
          if (state.horizontal && Math.abs(dx) >= SWIPE_THRESHOLD) toggleActions(dx < 0);
          clearSwipe();
        }}
        onPointerCancel={clearSwipe}
        onLostPointerCapture={(event) => {
          // 整行接管触摸时，子元素的 lostpointercapture 也会冒泡到这里。
          if (event.target === event.currentTarget && swipe.current?.id === event.pointerId) clearSwipe();
        }}
        onPointerLeave={() => { if (!swipe.current?.horizontal) clearSwipe(); }}
        onKeyDown={(event) => {
          if (busy || pending) return;
          if (event.key === "ArrowLeft" || (event.target === event.currentTarget && (event.key === "Enter" || event.key === " "))) {
            event.preventDefault();
            if (!open) event.currentTarget.focus();
            toggleActions(event.key === "ArrowLeft" || !open);
          } else if (open && (event.key === "ArrowRight" || event.key === "Escape")) {
            event.preventDefault();
            event.currentTarget.focus();
            toggleActions(false);
          }
        }}
      >
        <div className="trash-row-body">
          {thumb ? (
            <div
              className="trash-thumb"
              role="img"
              aria-label={t("放大查看：{appName}", { appName: record.appName || record.fileName })}
              tabIndex={busy || open ? -1 : 0}
              onPointerEnter={(event) => {
                if (event.pointerType !== "touch") preview(event.currentTarget, event.clientX);
              }}
              onPointerLeave={() => handleHoverEnd(entry.id)}
              onFocus={(event) => {
                if (event.currentTarget.matches(":focus-visible")) preview(event.currentTarget);
              }}
              onBlur={() => handleHoverEnd(entry.id)}
            >
              <img alt="" draggable={false} loading={trash.thumbnailLoading(thumb.src)} decoding="async" src={thumb.src} onError={(event) => { event.currentTarget.hidden = true; }} />
              <ImageIcon aria-hidden="true" />
            </div>
          ) : (
            <div className="trash-thumb" aria-hidden="true"><Film /></div>
          )}
          <div className="trash-details">
            <div className="trash-name" title={record.fileName}>{record.appName || record.fileName}</div>
            <div className="trash-meta">
              {t(thumb ? "截图" : "窗口录屏")} · {formatBytes(record.sizeBytes)} · {formatCalendarDate(entry.trashedAt, Date.now(), language)} {formatClock(entry.trashedAt)}
            </div>
          </div>
        </div>
        <div className="trash-row-actions" aria-hidden={!open} inert={!open}>
          <button type="button" className="tb-btn trash-action" aria-label={t("恢复 {name}", { name: record.fileName })} title={t("恢复")} disabled={busy}
            onClick={() => void perform(() => restoreTrash(entry.id), t("已恢复到历史记录"))}>
            <RotateCcw aria-hidden="true" />
          </button>
          <button type="button" className="tb-btn trash-action is-danger" aria-label={t("永久删除 {name}", { name: record.fileName })} title={t("永久删除")} disabled={busy}
            onClick={(event) => confirm([entry.id], event.currentTarget)}>
            <Trash2 aria-hidden="true" />
          </button>
        </div>
      </li>
    );
  }), [entries, start, end, count, virtualized, trash, busy, pending, openId, t, language, handleHoverStart, handleHoverEnd, dismissHover, clearSwipe, perform, confirm]);

  return (
    <div className="mw-page trash-page" onPointerDownCapture={(event) => {
      if (openId && (event.target as Element).closest<HTMLElement>(".trash-row")?.dataset.trashId !== openId) setOpenId(null);
    }}>
      <Toolbar title={t("回收站")}>
        {!error && !!entries?.length && (
          <button type="button" className="tb-btn is-danger" aria-label={t("清空回收站")} title={t("清空回收站")} disabled={busy}
            onClick={(event) => confirm(entries.map((entry) => entry.id), event.currentTarget)}>
            <Trash2 aria-hidden="true" />
          </button>
        )}
      </Toolbar>
      <div className="mw-scroll" role="region" aria-label={t("回收站内容")} tabIndex={-1} ref={focusTarget}
        onScroll={() => { clearSwipe(); setOpenId(null); onPreviewScroll(); syncScroll(); }}>
        {error ? (
          <div className="empty mw-empty">
            <h2 className="empty-title">{t("无法读取回收站")}</h2>
            <button type="button" className="btn" onClick={() => void trash.read()}>{t("重试")}</button>
          </div>
        ) : entries === null ? (
          <LoadingState text={t("正在读取回收站…")} />
        ) : entries.length === 0 ? (
          <div className="empty mw-empty"><h2 className="empty-title">{t("回收站为空")}</h2></div>
        ) : (
          <ul className="trash-list" style={virtualized ? { height: count * TRASH_ROW_HEIGHT, boxSizing: "content-box" } : undefined}>
            {rows}
          </ul>
        )}
      </div>
      {hoverAnchor && !pending && !busy && !error && <HoverPreview anchor={hoverAnchor} />}
      {pending && (
        <ConfirmDialog
          title={t(pending.length === 1 ? "永久删除这项？" : "永久删除 {count} 项？", { count: pending.length })}
          body={t("文件会从本机一起删掉，没法恢复。")}
          confirmLabel={t("永久删除")}
          busy={busy}
          onCancel={cancel}
          onConfirm={() => void perform(() => purgeTrash(pending))}
        />
      )}
    </div>
  );
}
