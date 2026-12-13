import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { Trash2 } from "lucide-react";
import { copyClipboardHistory, deleteClipboardHistory } from "../lib/backend";
import { clipboardThumbUrl } from "../lib/media";
import { formatClock, groupByDay } from "../lib/format";
import { matchesSearchEntry } from "../lib/dateSearch";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { HoverPreview } from "../components/HoverPreview";
import { useImagePreview } from "../hooks/useImagePreview";
import { useInitialThumbnails } from "../hooks/useInitialThumbnails";
import { useListViewport } from "../hooks/useListViewport";
import { CLIPBOARD_TEXT_HEIGHT } from "../lib/listViewport";
import { LoadingState } from "../components/LoadingState";
import { SearchField } from "../components/SearchField";
import { Toolbar } from "../app/Shell";
import { errorText, useApp } from "../app/context";
import { useI18n } from "../lib/i18n";
import type { ClipboardHistoryEntry } from "../types";

const MAX_PREVIEW_CHARS = 320;
const MAX_TITLE_CHARS = 600;
const THUMB_MAX_WIDTH = 200;
const THUMB_MAX_HEIGHT = 64;

function clipboardRowHeight(record: ClipboardHistoryEntry): number {
  if (record.kind === "image") {
    return thumbDimensions(record.width, record.height).height + 20;
  }
  return CLIPBOARD_TEXT_HEIGHT;
}

function previewText(text: string): string {
  const truncated = text.length > MAX_PREVIEW_CHARS;
  const slice = truncated ? text.slice(0, MAX_PREVIEW_CHARS) : text;
  const collapsed = slice.replace(/\s+/g, " ").trim();
  return truncated ? `${collapsed}…` : collapsed;
}

function previewTitle(text: string): string {
  return text.length > MAX_TITLE_CHARS ? `${text.slice(0, MAX_TITLE_CHARS)}…` : text;
}

function thumbDimensions(width: number, height: number): { width: number; height: number } {
  if (width <= 0 || height <= 0) return { width: 96, height: THUMB_MAX_HEIGHT };
  const scale = Math.min(1, THUMB_MAX_WIDTH / width, THUMB_MAX_HEIGHT / height);
  return {
    width: Math.max(1, Math.round(width * scale)),
    height: Math.max(1, Math.round(height * scale)),
  };
}

/**
 * 剪贴板历史：始终记录复制的文字与图片，按天分组。
 * 点一条把它放回剪贴板；可单条删除或整个清空。密码管理器标记的敏感内容不会出现在这里。
 */
export function ClipboardPage() {
  const { notify, pageCache } = useApp();
  const { t } = useI18n();
  const { clipboard, clipboardChanged } = pageCache;
  const { items, error } = useSyncExternalStore(clipboard.subscribe, clipboard.getSnapshot);
  const [query, setQuery] = useState("");
  const [confirmClear, setConfirmClear] = useState(false);
  const [busy, setBusy] = useState(false);
  const { hoverAnchor, handleHoverStart, handleHoverEnd, dismissHover, onPreviewScroll } = useImagePreview("clipboard-image");
  const [dayMetrics, setDayMetrics] = useState({ firstListTop: 34, dayStepOverhead: 52 });
  const scrollRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  useInitialThumbnails(scrollRef, !!items?.length && !error);
  // 本页内点击「放回剪贴板」生成的新条目暂不在当前视图插入，等离开本页再回来时自然显示。
  const deferredIdsRef = useRef<Set<string>>(new Set());

  useLayoutEffect(dismissHover, [items, dismissHover]);
  useEffect(() => {
    if (error) notify(errorText(error), "error");
  }, [error, notify]);

  const records = useMemo(() => {
    const deferred = deferredIdsRef.current;
    return items && deferred.size ? items.filter((item) => !deferred.has(item.id)) : items;
  }, [items]);
  const filtered = useMemo(() => {
    const sorted = [...(records ?? [])].sort((a, b) => b.createdAt - a.createdAt);
    if (!query.trim()) return sorted;
    return sorted.filter((item) => matchesSearchEntry(item.createdAt, item.kind === "text" ? [item.text] : [], query));
  }, [records, query]);
  const groups = useMemo(() => groupByDay(filtered, (item) => item.createdAt), [filtered]);
  const hasGroups = records !== null && groups.length > 0;
  const { top: winTop, bottom: winBottom, virtualized, syncScroll } = useListViewport(scrollRef, filtered.length);
  const updateQuery = useCallback((next: string) => {
    dismissHover();
    setQuery(next);
    if (scrollRef.current) scrollRef.current.scrollTop = 0;
    syncScroll();
  }, [dismissHover, syncScroll]);

  useLayoutEffect(() => {
    if (!virtualized || !hasGroups) return;
    const scrollEl = scrollRef.current;
    const node = listRef.current;
    if (!scrollEl || !node) return;
    const measure = () => {
      if (!scrollEl.clientHeight) return;
      const lists = node.querySelectorAll<HTMLElement>(".prompt-list");
      const firstList = lists[0];
      if (!firstList) return;
      const firstRect = firstList.getBoundingClientRect();
      const firstListTop = Math.round(firstRect.top - scrollEl.getBoundingClientRect().top + scrollEl.scrollTop);
      const dayStepOverhead = lists.length >= 2 ? Math.round(lists[1].getBoundingClientRect().top - firstRect.bottom) : 52;
      if (firstListTop <= 0 || dayStepOverhead <= 0) return;
      setDayMetrics((prev) => prev.firstListTop === firstListTop && prev.dayStepOverhead === dayStepOverhead
        ? prev : { firstListTop, dayStepOverhead });
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [virtualized, hasGroups, groups.length]);

  const groupLayouts = useMemo(() => {
    let y = dayMetrics.firstListTop;
    return groups.map((group) => {
      const rowTops: number[] = [];
      let top = 0;
      for (let i = 0; i < group.items.length; i++) {
        rowTops.push(top);
        top += clipboardRowHeight(group.items[i]);
      }
      const listTop = y;
      const totalHeight = top;
      y += totalHeight + dayMetrics.dayStepOverhead;
      return { group, rowTops, totalHeight, listTop };
    });
  }, [groups, dayMetrics]);

  const copyById = useCallback(async (id: string) => {
    dismissHover();
    try {
      const created = await copyClipboardHistory(id);
      deferredIdsRef.current.add(created.entry.id);
      clipboardChanged(created);
      notify(t("已放回剪贴板"));
    } catch (error) {
      notify(errorText(error), "error");
    }
  }, [dismissHover, notify, clipboardChanged, t]);

  const remove = useCallback(async (ids: string[]) => {
    dismissHover();
    setBusy(true);
    try {
      await deleteClipboardHistory(ids);
      for (const id of ids) deferredIdsRef.current.delete(id);
      // 删除期间可能收到新的复制事件，只从最新列表里移除已提交的 ID。
      const { items: current } = clipboard.getSnapshot();
      const deleted = new Set(ids);
      if (current) clipboard.replace(current.filter((item) => !deleted.has(item.id)));
      else clipboard.invalidate();
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setBusy(false);
      setConfirmClear(false);
    }
  }, [clipboard, dismissHover, notify]);

  const deleteById = useCallback((id: string) => {
    void remove([id]);
  }, [remove]);

  const toolbar = (
    <Toolbar title={t("剪贴板")}>
      <SearchField value={query} onChange={updateQuery} label={t("搜索剪贴板历史")} placeholder={t("搜索内容或日期")} />
      {!error && (records?.length ?? 0) > 0 && (
        <button
          type="button"
          className="tb-btn"
          aria-label={t("清空剪贴板历史")}
          title={t("清空剪贴板历史")}
          onClick={() => { dismissHover(); setConfirmClear(true); }}
        >
          <Trash2 aria-hidden="true" />
        </button>
      )}
    </Toolbar>
  );

  const body = useMemo(() => {
    if (error) {
      return (
        <div className="empty mw-empty">
          <h2 className="empty-title">{t("无法读取剪贴板历史")}</h2>
          <button type="button" className="btn" onClick={() => void clipboard.read()}>{t("重试")}</button>
        </div>
      );
    }
    if (records === null) {
      return <LoadingState text={t("正在读取剪贴板历史…")} />;
    }
    if (records.length === 0) {
      return (
        <div className="empty mw-empty">
          <h2 className="empty-title">{t("还没有剪贴板记录")}</h2>
          <p className="empty-body">{t("复制一段文字或一张图片，稍等片刻就会出现在这里。密码管理器标记的敏感内容不会被记录。")}</p>
        </div>
      );
    }
    if (filtered.length === 0) {
      return (
        <p className="empty-line mw-empty-line">
          {t("没有含「{query}」的剪贴板记录。", { query: query.trim() })}
          <button type="button" className="link" onClick={() => updateQuery("")}>{t("清除筛选")}</button>
        </p>
      );
    }
    const row = (item: ClipboardHistoryEntry) => (
      <ClipboardRow
        key={item.id}
        record={item}
        rowHeight={virtualized ? clipboardRowHeight(item) : undefined}
        thumbnailLoading={clipboard.thumbnailLoading}
        onCopy={copyById}
        onDelete={deleteById}
        onHoverStart={handleHoverStart}
        onHoverEnd={handleHoverEnd}
      />
    );

    return (
      <div className="prompt-groups" ref={listRef}>
        {groupLayouts.map(({ group, rowTops, totalHeight, listTop }) => {
          if (!virtualized) {
            return (
              <section className="day" key={group.key} aria-label={group.label}>
                <div className="day-label">
                  <h2 className="day-title">{group.label}</h2>
                </div>
                <div className="prompt-list">{group.items.map(row)}</div>
              </section>
            );
          }

          const relTop = winTop - listTop;
          const relBottom = winBottom - listTop;
          if (relBottom < 0 || relTop > totalHeight) {
            return (
              <section className="day" key={group.key} aria-label={group.label}>
                <div className="day-label">
                  <h2 className="day-title">{group.label}</h2>
                </div>
                <div className="prompt-list" style={{ height: totalHeight }} />
              </section>
            );
          }

          let startRow = 0;
          while (
            startRow < group.items.length
            && rowTops[startRow] + clipboardRowHeight(group.items[startRow]) < relTop
          ) {
            startRow++;
          }
          let endRow = startRow;
          while (endRow < group.items.length && rowTops[endRow] <= relBottom) {
            endRow++;
          }
          const topPad = startRow < group.items.length ? rowTops[startRow] : 0;

          return (
            <section className="day" key={group.key} aria-label={group.label}>
              <div className="day-label">
                <h2 className="day-title">{group.label}</h2>
              </div>
              <div
                className="prompt-list"
                style={{ height: totalHeight, paddingTop: topPad, boxSizing: "border-box" }}
              >
                {group.items.slice(startRow, endRow).map(row)}
              </div>
            </section>
          );
        })}
      </div>
    );
  }, [
    clipboard,
    error,
    records,
    t,
    filtered.length,
    query,
    updateQuery,
    virtualized,
    winTop,
    winBottom,
    groupLayouts,
    copyById,
    deleteById,
    handleHoverStart,
    handleHoverEnd,
  ]);

  return (
    <div className="mw-page clipboard-page">
      {toolbar}
      <div className="clipboard-body">
        <div className="mw-scroll clipboard-scroll" ref={scrollRef} onScroll={() => { onPreviewScroll(); syncScroll(); }}>
          {body}
        </div>
      </div>
      {hoverAnchor && !confirmClear && <HoverPreview anchor={hoverAnchor} />}
      {confirmClear && (
        <ConfirmDialog
          title={t("清空剪贴板历史？")}
          body={t("所有记录和图片会被删除，无法恢复。")}
          confirmLabel={t("清空")}
          busy={busy}
          onConfirm={() => void remove((items ?? []).map((item) => item.id))}
          onCancel={() => setConfirmClear(false)}
        />
      )}
    </div>
  );
}

const ClipboardRow = memo(function ClipboardRow({ record, rowHeight, thumbnailLoading, onCopy, onDelete, onHoverStart, onHoverEnd }: {
  record: ClipboardHistoryEntry;
  rowHeight?: number;
  thumbnailLoading: (url: string) => "eager" | "lazy";
  onCopy: (id: string) => void;
  onDelete: (id: string) => void;
  onHoverStart: (record: ClipboardHistoryEntry, node: HTMLElement, pointerX?: number) => void;
  onHoverEnd: (id: string) => void;
}) {
  const { t } = useI18n();
  const isImage = record.kind === "image";
  const summary = isImage
    ? t("图片 {width} × {height}", { width: record.width, height: record.height })
    : previewText(record.text);
  const box = isImage ? thumbDimensions(record.width, record.height) : null;
  const src = isImage ? clipboardThumbUrl(record.id) : "";
  return (
    <div className="clip-entry" style={rowHeight === undefined ? undefined : { height: rowHeight }}>
      <button
        type="button"
        className="clip-main"
        onClick={() => onCopy(record.id)}
        onFocus={isImage ? (event) => {
          const thumb = event.currentTarget.querySelector<HTMLElement>(".clip-thumb");
          if (thumb && event.currentTarget.matches(":focus-visible")) onHoverStart(record, thumb);
        } : undefined}
        onBlur={isImage ? () => onHoverEnd(record.id) : undefined}
      >
        <time className="mono small quiet">{formatClock(record.createdAt)}</time>
        {isImage && box ? (
          <img
            className="clip-thumb"
            loading={thumbnailLoading(src)}
            src={src}
            alt={summary}
            width={box.width}
            height={box.height}
            decoding="async"
            onPointerEnter={(event) => {
              if (event.pointerType !== "touch") onHoverStart(record, event.currentTarget, event.clientX);
            }}
            onPointerLeave={() => onHoverEnd(record.id)}
          />
        ) : (
          <span className="clip-text" title={previewTitle(record.text)}>{summary}</span>
        )}
      </button>
      <button
        type="button"
        className="clip-delete"
        aria-label={t("删除这条记录")}
        title={t("删除这条记录")}
        onClick={() => onDelete(record.id)}
      >
        <Trash2 aria-hidden="true" />
      </button>
    </div>
  );
});
