import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Film, ImageIcon, RotateCcw, Trash2 } from "lucide-react";
import { Toolbar } from "../app/Shell";
import { errorText, useApp } from "../app/context";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { HoverPreview } from "../components/HoverPreview";
import { useImagePreview } from "../hooks/useImagePreview";
import { LoadingState } from "../components/LoadingState";
import { listTrash, onRecordingsChanged, onSnapshotsChanged, purgeTrash, restoreTrash } from "../lib/backend";
import { formatBytes, formatCalendarDate, formatClock } from "../lib/format";
import { useI18n } from "../lib/i18n";
import { trashThumbUrl } from "../lib/media";
import type { TrashEntry } from "../types";

function sameTrashEntries(a: TrashEntry[] | null, b: TrashEntry[]): boolean {
  if (!a || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const x = a[i];
    const y = b[i];
    if (
      x.id !== y.id
      || x.kind !== y.kind
      || x.trashedAt !== y.trashedAt
      || x.record.id !== y.record.id
      || x.record.fileName !== y.record.fileName
      || x.record.sizeBytes !== y.record.sizeBytes
    ) {
      return false;
    }
  }
  return true;
}

export function TrashPage() {
  const { notify, pageCache } = useApp();
  const { t, language } = useI18n();
  const [entries, setEntries] = useState<TrashEntry[] | null>(() => pageCache?.trash?.entries ?? null);
  const entriesRef = useRef<TrashEntry[] | null>(entries);
  entriesRef.current = entries;
  const [loadFailed, setLoadFailed] = useState(false);
  const [pending, setPending] = useState<string[] | null>(null);
  const [busy, setBusy] = useState(false);
  const { hoverAnchor, handleHoverStart, handleHoverEnd, dismissHover, onPreviewScroll } = useImagePreview("trash-image");
  const request = useRef(0);
  const focusTarget = useRef<HTMLDivElement>(null);
  const dialogTrigger = useRef<HTMLButtonElement>(null);

  const refresh = useCallback(async () => {
    const revision = ++request.current;
    try {
      const next = await listTrash();
      if (revision !== request.current) return;
      setLoadFailed(false);
      if (entriesRef.current !== null && sameTrashEntries(entriesRef.current, next)) {
        return;
      }
      dismissHover();
      setEntries(next);
    } catch (error) {
      if (revision !== request.current) return;
      dismissHover();
      setLoadFailed(true);
      notify(errorText(error), "error");
    }
  }, [notify, dismissHover]);

  useEffect(() => {
    if (pageCache && entries !== null) {
      pageCache.trash = { entries };
    }
  }, [pageCache, entries]);

  useEffect(() => {
    void refresh();
    const subscriptions = [onSnapshotsChanged(() => void refresh()), onRecordingsChanged(() => void refresh())];
    return () => {
      request.current += 1;
      for (const subscription of subscriptions) void subscription.then((unlisten) => unlisten()).catch(() => {});
    };
  }, [refresh]);

  const perform = useCallback(async (operation: () => Promise<void>, message?: string) => {
    dismissHover();
    setBusy(true);
    try {
      await operation();
      if (pageCache) pageCache.history = null;
      if (message) notify(message);
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      await refresh();
      setBusy(false);
      setPending(null);
      focusTarget.current?.focus();
    }
  }, [dismissHover, notify, pageCache, refresh]);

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
  const rows = useMemo(() => entries?.map((entry) => {
    const { record } = entry;
    const thumb = entry.kind === "snapshot"
      ? { id: entry.id, width: entry.record.width, height: entry.record.height }
      : null;
    function preview(node: HTMLElement, pointerX?: number) {
      if (!thumb || busy) return;
      handleHoverStart(thumb, node, pointerX, node.parentElement?.querySelector(".tb-btn"));
    }
    return (
      <li className="trash-row" key={entry.id}>
        {thumb ? (
          <div
            className="trash-thumb"
            role="img"
            aria-label={t("放大查看：{appName}", { appName: record.appName || record.fileName })}
            tabIndex={busy ? -1 : 0}
            onPointerEnter={(event) => {
              if (event.pointerType !== "touch") preview(event.currentTarget, event.clientX);
            }}
            onPointerLeave={() => handleHoverEnd(entry.id)}
            onFocus={(event) => {
              if (event.currentTarget.matches(":focus-visible")) preview(event.currentTarget);
            }}
            onBlur={() => handleHoverEnd(entry.id)}
          >
            <img alt="" loading="lazy" decoding="async" src={trashThumbUrl(entry.id)} onError={(event) => { event.currentTarget.hidden = true; }} />
            <ImageIcon aria-hidden="true" />
          </div>
        ) : (
          <div className="trash-thumb" aria-hidden="true"><Film /></div>
        )}
        <div className="trash-details">
          <div className="trash-name" title={record.fileName}>{record.appName || record.fileName}</div>
          <div className="trash-meta">
            {t(thumb ? "截图" : "录制")} · {formatBytes(record.sizeBytes)} · {formatCalendarDate(entry.trashedAt, Date.now(), language)} {formatClock(entry.trashedAt)}
          </div>
        </div>
        <button type="button" className="tb-btn" aria-label={t("恢复 {name}", { name: record.fileName })} title={t("恢复")} disabled={busy}
          onClick={() => void perform(() => restoreTrash(entry.id), t("已恢复到历史记录"))}>
          <RotateCcw aria-hidden="true" />
        </button>
        <button type="button" className="tb-btn is-danger" aria-label={t("永久删除 {name}", { name: record.fileName })} title={t("永久删除")} disabled={busy}
          onClick={(event) => confirm([entry.id], event.currentTarget)}>
          <Trash2 aria-hidden="true" />
        </button>
      </li>
    );
  }), [entries, busy, t, language, handleHoverStart, handleHoverEnd, perform, confirm]);

  return (
    <div className="mw-page trash-page">
      <Toolbar title={t("回收站")}>
        {!!entries?.length && (
          <button type="button" className="tb-btn is-danger" aria-label={t("清空回收站")} title={t("清空回收站")} disabled={busy}
            onClick={(event) => confirm(entries.map((entry) => entry.id), event.currentTarget)}>
            <Trash2 aria-hidden="true" />
          </button>
        )}
      </Toolbar>
      <div className="mw-scroll" role="region" aria-label={t("回收站内容")} tabIndex={-1} ref={focusTarget} onScroll={onPreviewScroll}>
        {loadFailed ? (
          <div className="empty mw-empty">
            <h2 className="empty-title">{t("无法读取回收站")}</h2>
            <button type="button" className="btn" onClick={() => void refresh()}>{t("重试")}</button>
          </div>
        ) : entries === null ? (
          <LoadingState text={t("正在读取回收站…")} />
        ) : entries.length === 0 ? (
          <div className="empty mw-empty"><h2 className="empty-title">{t("回收站为空")}</h2></div>
        ) : (
          <ul className="trash-list">
            {rows}
          </ul>
        )}
      </div>
      {hoverAnchor && !pending && !busy && !loadFailed && <HoverPreview anchor={hoverAnchor} />}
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
