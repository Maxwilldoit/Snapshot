import { LITE } from "../lib/edition";
import { useCallback, useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState } from "react";
import { CheckCheck, FolderOpen, Trash2, X } from "lucide-react";
import {
  annotateSnapshot,
  copySnapshot,
  deleteRecordings,
  deleteSnapshots,
  listRecordings,
  listSnapshots,
  onRecordingsChanged,
  onSnapshotsChanged,
  copyImageText, setMediaFlags, pinSnapshot, openSnapshotsDir, openRecordingLocation,
} from "../lib/backend";
import { formatBytes, groupByDay } from "../lib/format";
import { appIdSearchName, matchesSearchEntry } from "../lib/dateSearch";
import { useFlip, wait, DURATION, stagger, usePresence } from "../lib/motion";
import { MediaTile } from "../components/MediaTile";
import {
  JustifiedGrid,
  OFFSCREEN_VERTICAL_RANGE,
  computeJustifiedGridLayout,
  getLastMeasuredGridWidth,
  setLastMeasuredGridWidth,
} from "../components/JustifiedGrid";
import { HoverPreview, type HoverPreviewAnchor } from "../components/HoverPreview";
import { PhotoViewer } from "../components/PhotoViewer";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { LoadingState } from "../components/LoadingState";
import { SearchField } from "../components/SearchField";
import { Menu, MenuItem, MenuSeparator } from "../components/Menu";
import { useImageText } from "../hooks/useImageText";
import { defaultFilter, HistoryFilters } from "../components/HistoryFilters";
import { Keys } from "../components/ui/Keys";
import { Toolbar } from "../app/Shell";
import { acceleratorOf } from "../lib/shortcuts";
import { errorText, useApp } from "../app/context";
import { useI18n } from "../lib/i18n";
import { mergeTimeline, type MediaItem, type RecordingMeta } from "../lib/mediaTimeline";
import { scrollBandAt, scrollBounds, VIRTUALIZE_THRESHOLD } from "../lib/listViewport";
import type { RecordingRecord, SnapshotRecord } from "../types";

type HistoryMenu = { item: MediaItem; anchor: HTMLElement; point: { x: number; y: number } };

const mediaItemSize = (item: MediaItem) => item;

function sameSnapshots(a: SnapshotRecord[] | null, b: SnapshotRecord[]): boolean {
  if (!a || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const x = a[i];
    const y = b[i];
    if (
      x.id !== y.id
      || x.createdAt !== y.createdAt
      || x.sizeBytes !== y.sizeBytes
      || x.width !== y.width
      || x.height !== y.height
      || x.fileName !== y.fileName
      || x.favorite !== y.favorite || x.pinned !== y.pinned
      || x.appName !== y.appName
      || x.appId !== y.appId
    ) {
      return false;
    }
  }
  return true;
}

function sameRecordings(a: RecordingRecord[], b: RecordingRecord[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const x = a[i];
    const y = b[i];
    if (
      x.id !== y.id || x.managed !== y.managed
      || x.createdAt !== y.createdAt
      || x.sizeBytes !== y.sizeBytes
      || x.fileName !== y.fileName
      || x.favorite !== y.favorite || x.pinned !== y.pinned
      || x.appName !== y.appName
      || x.appId !== y.appId
    ) {
      return false;
    }
  }
  return true;
}

type HistoryChange = <T extends SnapshotRecord | RecordingRecord>(items: T[]) => T[];
type HistoryRead = { pending: HistoryChange[] | null; applied?: boolean };

/** 历史：日期自然随列表滚动 + 同行等高拼图 + 右侧极简时间尺；悬停左右浮出无损原图与元信息预览，点击快照直达标注。 */
export function HistoryPage({ active = true }: { active?: boolean } = {}) {
  const { settings, caps, notify, conflicts, pendingPreviewId, consumePreviewId, navigate, pageCache } = useApp();
  const { t, language } = useI18n();
  const activeRef = useRef(active);
  activeRef.current = active;
  const cachedHistory = pageCache.history;
  const cachedMeta = pageCache.recordingMeta;
  const [staggerDone, setStaggerDone] = useState(() => cachedHistory !== null);
  const [snapshots, setSnapshots] = useState<SnapshotRecord[] | null>(() => cachedHistory?.snapshots ?? null);
  const [recordings, setRecordings] = useState<RecordingRecord[]>(() => cachedHistory?.recordings ?? []);
  const snapshotsRef = useRef<SnapshotRecord[] | null>(snapshots);
  const recordingsRef = useRef<RecordingRecord[]>(recordings);
  const [recordingMeta, setRecordingMeta] = useState<Record<string, RecordingMeta>>(() => cachedMeta);
  const metaRef = useRef<Record<string, RecordingMeta>>(cachedMeta);
  const [filter, setFilter] = useState(defaultFilter);
  const [query, setQuery] = useState("");
  const [selecting, setSelecting] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [anchor, setAnchor] = useState<string | null>(null);
  const [previewId, setPreviewId] = useState<string | null>(null);
  const [hoverAnchor, setHoverAnchor] = useState<HoverPreviewAnchor | null>(null);
  const [contextMenu, setContextMenu] = useState<HistoryMenu | null>(null);
  const closeMenu = useCallback(() => setContextMenu(null), []);
  const [deleteIds, setDeleteIds] = useState<string[] | null>(null);
  const confirming = deleteIds !== null;
  const [deleting, setDeleting] = useState(false);
  const deletingRef = useRef(false);
  const [leaving, setLeaving] = useState<Set<string>>(new Set());
  const [fresh, setFresh] = useState<Set<string>>(new Set());
  const [scrollBand, setScrollBand] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(() =>
    typeof window !== "undefined" && window.innerHeight ? window.innerHeight : 760,
  );
  const [dayMetrics, setDayMetrics] = useState({ firstGridTop: 40, dayStepOverhead: 52 });
  const [gridWidth, setGridWidth] = useState(() => {
    const cached = getLastMeasuredGridWidth();
    if (cached > 0) return cached;
    if (typeof document !== "undefined" && document.documentElement.clientWidth > 220) {
      const clientW = document.documentElement.clientWidth;
      const sideW = Math.min(200, Math.max(176, clientW * 0.185));
      return Math.max(0, Math.floor(clientW - sideW - 44));
    }
    return 0;
  });
  const known = useRef<Set<string> | null>(null);
  const reads = useRef<Record<MediaItem["kind"], HistoryRead>>({
    snapshot: { pending: null }, recording: { pending: null },
  });
  const scrollRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const flip = useFlip(listRef);
  const pendingHandled = useRef<string | null>(null);
  const hoveredTargetRef = useRef<{ id: string; node: HTMLElement; pointerX?: number } | null>(null);
  const hoverAnchorRef = useRef<HoverPreviewAnchor | null>(null);
  hoverAnchorRef.current = hoverAnchor;
  const suppressHoverOnCloseRef = useRef(false);
  const scrollingRef = useRef(false);
  const scrollIdleTimerRef = useRef<number | null>(null);

  const dismissHoverCold = useCallback(() => {
    const hadHover = hoveredTargetRef.current !== null || hoverAnchorRef.current !== null;
    hoveredTargetRef.current = null;
    if (hadHover) setHoverAnchor(null);
  }, []);

  const updateQuery = useCallback((next: string) => {
    setQuery(next);
    setScrollBand(0);
    if (scrollRef.current && scrollRef.current.scrollTop !== 0) {
      scrollRef.current.scrollTop = 0;
    }
  }, []);

  const handleScroll = useCallback(() => {
    scrollingRef.current = true;
    if (scrollIdleTimerRef.current !== null) window.clearTimeout(scrollIdleTimerRef.current);
    scrollIdleTimerRef.current = window.setTimeout(() => {
      scrollingRef.current = false;
      scrollIdleTimerRef.current = null;
    }, 140);
    dismissHoverCold();
    const scrollEl = scrollRef.current;
    if (scrollEl) {
      const nextBand = scrollBandAt(scrollEl.scrollTop);
      if (nextBand > 0) setStaggerDone(true);
      setScrollBand((prev) => (prev === nextBand ? prev : nextBand));
    }
  }, [dismissHoverCold]);

  useEffect(() => () => {
    if (scrollIdleTimerRef.current !== null) window.clearTimeout(scrollIdleTimerRef.current);
  }, []);

  const annotateItem = useCallback((item: MediaItem) => {
    void annotateSnapshot(item.id).catch((error) => notify(errorText(error), "error"));
  }, [notify]);

  const reportMeta = useCallback((id: string, meta: RecordingMeta) => {
    const previous = metaRef.current[id];
    if (previous?.durationMs === meta.durationMs && previous.width === meta.width && previous.height === meta.height) return;
    metaRef.current = { ...metaRef.current, [id]: meta };
    setRecordingMeta(metaRef.current);
    setHoverAnchor((current) => (
      current && current.item.id === id
        ? { ...current, item: { ...current.item, width: meta.width, height: meta.height, durationMs: meta.durationMs } }
        : current
    ));
  }, []);

  const refresh = useCallback(async (kind?: MediaItem["kind"]) => {
    const request = async (type: MediaItem["kind"]) => {
      const changes: HistoryChange[] = [];
      const read: HistoryRead = { pending: changes };
      reads.current[type] = read;
      try {
        if (type === "snapshot") {
          let next = await listSnapshots();
          if (read !== reads.current.snapshot || !Array.isArray(next)) return;
          for (const change of changes) next = change(next);
          read.applied = true;
          if (snapshotsRef.current && sameSnapshots(snapshotsRef.current, next)) return;
          if (snapshotsRef.current && activeRef.current) flip.capture();
          snapshotsRef.current = next;
          setSnapshots(next);
        } else {
          let next = await listRecordings();
          if (read !== reads.current.recording || !Array.isArray(next)) return;
          for (const change of changes) next = change(next);
          read.applied = true;
          if (sameRecordings(recordingsRef.current, next)) return;
          if (activeRef.current) flip.capture();
          recordingsRef.current = next;
          setRecordings(next);
        }
      } catch (error) {
        if (read !== reads.current[type]) return;
        if (type === "snapshot" && !snapshotsRef.current) {
          snapshotsRef.current = [];
          setSnapshots(snapshotsRef.current);
        }
        notify(errorText(error), "error");
      } finally {
        read.pending = null;
      }
    };
    if (kind) await request(kind);
    else await Promise.all([request("snapshot"), request("recording")]);
  }, []);

  useEffect(() => {
    pageCache.recordingMeta = recordingMeta;
    if (snapshots !== null) {
      pageCache.history = { snapshots, recordings };
    }
  }, [pageCache, snapshots, recordings, recordingMeta]);

  useEffect(() => {
    void refresh();
    const pendingSnapshots = onSnapshotsChanged((record) => {
      // A capture event carries the saved record. Other changes (edits, restores,
      // directory changes) invalidate the snapshot list only.
      if (reads.current.snapshot.pending || !record?.id || !snapshotsRef.current) return void refresh("snapshot");
      if (snapshotsRef.current.some((item) => item.id === record.id)) return;
      if (activeRef.current) flip.capture();
      const next = [record, ...snapshotsRef.current];
      snapshotsRef.current = next;
      setSnapshots(next);
    });
    const pendingRecordings = onRecordingsChanged(() => void refresh("recording"));
    return () => {
      void pendingSnapshots.then((unlisten) => unlisten()).catch(() => {});
      void pendingRecordings.then((unlisten) => unlisten()).catch(() => {});
    };
  }, [refresh]);

  const wasActiveRef = useRef(active);
  useEffect(() => {
    const wasActive = wasActiveRef.current;
    wasActiveRef.current = active;
    if (!active) {
      setStaggerDone(true);
      dismissHoverCold();
      setContextMenu(null);
      setPreviewId(null);
      return;
    }
    if (!wasActive) {
      void refresh();
    }
  }, [active, dismissHoverCold, refresh]);

  const items = useMemo(
    () => (snapshots === null ? null : mergeTimeline(snapshots, recordings, recordingMeta)),
    [snapshots, recordings, recordingMeta],
  );

  useEffect(() => {
    if (!pendingPreviewId) {
      pendingHandled.current = null;
      return;
    }
    if (!active || items === null || pendingHandled.current === pendingPreviewId) return;
    pendingHandled.current = pendingPreviewId;
    const item = items.find((item) => item.id === pendingPreviewId);
    if (item) {
      if (item.kind === "snapshot") annotateItem(item);
      else setPreviewId(item.id);
    }
    consumePreviewId();
  }, [active, pendingPreviewId, items, consumePreviewId, annotateItem]);

  useEffect(() => {
    if (!fresh.size) return;
    const timer = window.setTimeout(() => setFresh(new Set()), 1400);
    return () => window.clearTimeout(timer);
  }, [fresh]);

  useEffect(() => {
    if (!items) return;
    const previous = known.current;
    if (previous && activeRef.current) {
      const added = items.filter((item) => !previous.has(item.id)).map((item) => item.id);
      if (added.length) setFresh(new Set(added));
    }
    known.current = new Set(items.map((item) => item.id));
  }, [items]);
  const textSearchAvailable = !LITE && Boolean(caps?.textRecognition?.available);
  const textMatches = useImageText(query, active && textSearchAvailable);
  const { filtered, groups, visibleIds } = useMemo(() => {
    void language;
    const pinned: MediaItem[] = [];
    const regular: MediaItem[] = [];
    const visibleIds: string[] = [];
    const search = query.trim();
    for (const item of items ?? []) {
      if ((filter.kind !== "all" && item.kind !== filter.kind)
        || (filter.favorites && !item.favorite) || (filter.pinned && !item.pinned)
        || (filter.source && item.appName !== filter.source)) continue;
      if (search && !matchesSearchEntry(
        item.createdAt,
        [item.appName, item.fileName, appIdSearchName(item.appId)],
        search,
        undefined,
        textMatches ? (token) => textMatches.get(token)?.has(item.id) ?? false : undefined,
      )) continue;
      if (item.managed !== false) visibleIds.push(item.id);
      (item.pinned && !filter.largest ? pinned : regular).push(item);
    }
    if (filter.largest) {
      regular.sort((a, b) => b.sizeBytes - a.sizeBytes);
      const groups = regular.length ? [{ key: "largest", label: t("大文件优先"), items: regular }] : [];
      return { filtered: regular, groups, visibleIds };
    }
    const groups = groupByDay(regular, (item) => item.createdAt);
    if (pinned.length) groups.unshift({ key: "pinned", label: t("已置顶"), items: pinned });
    return { filtered: pinned.length ? pinned.concat(regular) : regular, groups, visibleIds };
  }, [items, query, filter, textMatches, language, t]);

  useLayoutEffect(() => {
    const target = hoveredTargetRef.current;
    if (target && !target.node.isConnected) dismissHoverCold();
  }, [filtered, dismissHoverCold]);

  const hasGroups = items !== null && groups.length > 0;
  useEffect(() => {
    if (staggerDone || !hasGroups) return;
    const timer = window.setTimeout(() => setStaggerDone(true), 650);
    return () => window.clearTimeout(timer);
  }, [staggerDone, hasGroups]);

  useLayoutEffect(() => {
    if (!hasGroups) return;
    const node = listRef.current;
    const scrollEl = scrollRef.current;
    if (!node) return;
    const measure = () => {
      const firstGrid = node.querySelector<HTMLElement>(".jgrid");
      const nextWidth = firstGrid
        ? Math.floor(firstGrid.clientWidth)
        : Math.max(0, Math.floor(node.clientWidth - 44));
      if (nextWidth > 0) {
        setLastMeasuredGridWidth(nextWidth);
        setGridWidth((prev) => (prev === nextWidth ? prev : nextWidth));
      }
      if (scrollEl) {
        const nextViewH = Math.ceil(scrollEl.clientHeight);
        if (nextViewH > 0) {
          setViewportHeight((prev) => (prev === nextViewH ? prev : nextViewH));
          const nextBand = scrollBandAt(scrollEl.scrollTop);
          setScrollBand((prev) => (prev === nextBand ? prev : nextBand));
        }
        if (firstGrid && nextWidth > 0 && nextViewH > 0) {
          const scrollRect = scrollEl.getBoundingClientRect();
          const firstRect = firstGrid.getBoundingClientRect();
          const measuredFirst = Math.round(firstRect.top - scrollRect.top + scrollEl.scrollTop);
          const grids = node.querySelectorAll<HTMLElement>(".jgrid");
          const measuredStep =
            grids.length >= 2
              ? Math.round(grids[1].getBoundingClientRect().top - firstRect.bottom)
              : 52;
          if (measuredFirst > 0 && measuredStep > 0) {
            setDayMetrics((prev) =>
              prev.firstGridTop === measuredFirst && prev.dayStepOverhead === measuredStep
                ? prev
                : { firstGridTop: measuredFirst, dayStepOverhead: measuredStep },
            );
          }
        }
      }
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    if (scrollEl) observer.observe(scrollEl);
    return () => observer.disconnect();
  }, [hasGroups, groups.length, active]);

  useLayoutEffect(() => {
    const scrollEl = scrollRef.current;
    if (!scrollEl) return;
    const nextBand = scrollBandAt(scrollEl.scrollTop);
    setScrollBand((prev) => (prev === nextBand ? prev : nextBand));
  }, [filtered.length, query, viewportHeight]);

  const groupLayouts = useMemo(() => {
    let startOrder = 0;
    let y = dayMetrics.firstGridTop;
    return groups.map((group) => {
      const layout = computeJustifiedGridLayout(group.items, mediaItemSize, gridWidth);
      const gridTop = y;
      const totalHeight = layout?.totalHeight ?? 0;
      y += totalHeight + dayMetrics.dayStepOverhead;
      const entry = {
        group,
        layout,
        gridTop,
        startIndex: startOrder,
      };
      startOrder += group.items.length;
      return entry;
    });
  }, [groups, gridWidth, dayMetrics]);

  const exitSelecting = useCallback(() => {
    setSelecting(false);
    setSelected(new Set());
    setAnchor(null);
  }, []);

  useEffect(() => {
    if (!items) return;
    const selectable = new Set(items.filter((item) => item.managed !== false).map((item) => item.id));
    setSelected((current) => {
      if (current.size === 0) return current;
      let pruned = false;
      for (const id of current) {
        if (!selectable.has(id)) {
          pruned = true;
          break;
        }
      }
      return pruned ? new Set([...current].filter((id) => selectable.has(id))) : current;
    });
    setAnchor((current) => (current && !selectable.has(current) ? null : current));
    if (selecting && selectable.size === 0) {
      exitSelecting();
    }
  }, [items, selecting, exitSelecting]);

  useEffect(() => {
    if (selecting || previewId || confirming || contextMenu) {
      dismissHoverCold();
    }
  }, [selecting, previewId, confirming, contextMenu, dismissHoverCold]);

  useEffect(() => {
    if (!active || (!selecting && !hoverAnchor) || previewId || confirming || contextMenu) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (hoverAnchor) dismissHoverCold();
      else if (selecting) exitSelecting();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, selecting, hoverAnchor, previewId, confirming, contextMenu, exitSelecting, dismissHoverCold]);

  const anchorRef = useRef(anchor);
  anchorRef.current = anchor;
  const filteredRef = useRef(filtered);
  filteredRef.current = filtered;
  const selectingRef = useRef(selecting);
  selectingRef.current = selecting;

  const toggle = useCallback((id: string, range: boolean) => {
    const currentAnchor = anchorRef.current;
    const list = filteredRef.current.filter((item) => item.managed !== false);
    if (!list.some((item) => item.id === id)) return;
    let usedRange = false;
    setSelected((current) => {
      const next = new Set(current);
      if (range && currentAnchor) {
        const from = list.findIndex((item) => item.id === currentAnchor);
        const to = list.findIndex((item) => item.id === id);
        if (from >= 0 && to >= 0) {
          usedRange = true;
          const [start, end] = from < to ? [from, to] : [to, from];
          list.slice(start, end + 1).forEach((item) => next.add(item.id));
          return next;
        }
      }
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
    if (!usedRange) setAnchor(id);
  }, []);

  const handleHoverStart = useCallback((item: MediaItem, node: HTMLElement, pointerX?: number) => {
    if (!activeRef.current || selectingRef.current || scrollingRef.current || suppressHoverOnCloseRef.current || !node.isConnected) return;
    hoveredTargetRef.current = { id: item.id, node, pointerX };
    const rect = node.getBoundingClientRect();
    const meta = item.kind === "recording" ? metaRef.current[item.id] : undefined;
    const latest = meta ? { ...item, width: meta.width, height: meta.height, durationMs: meta.durationMs } : item;
    setHoverAnchor({
      item: latest,
      rect: {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
        width: rect.width,
        height: rect.height,
      },
      pointerX,
    });
  }, []);

  const handleHoverMove = useCallback((pointerX: number) => {
    if (hoveredTargetRef.current) {
      hoveredTargetRef.current.pointerX = pointerX;
    }
  }, []);

  const handleHoverEnd = useCallback((item: MediaItem) => {
    if (hoveredTargetRef.current?.id === item.id) {
      hoveredTargetRef.current = null;
    }
    setHoverAnchor((current) => (current?.item.id === item.id ? null : current));
  }, []);

  const open = useCallback((item: MediaItem, event: React.MouseEvent) => {
    dismissHoverCold();
    if (selectingRef.current) {
      if (item.managed === false) return;
      toggle(item.id, event.shiftKey);
    } else if (event.shiftKey && item.managed !== false) {
      setSelecting(true);
      toggle(item.id, false);
    } else if (item.kind === "snapshot") {
      annotateItem(item);
    } else {
      setPreviewId(item.id);
    }
  }, [toggle, annotateItem, dismissHoverCold]);

  const openContextMenu = useCallback((item: MediaItem, menuAnchor: HTMLElement, point: { x: number; y: number }) => {
    dismissHoverCold();
    setContextMenu({ item, anchor: menuAnchor, point });
  }, [dismissHoverCold]);

  function selectItem(item: MediaItem) {
    setSelecting(true);
    toggle(item.id, false);
  }

  function menuAction(action: (item: MediaItem) => void) {
    if (!contextMenu) return;
    contextMenu.anchor.focus({ preventScroll: true });
    closeMenu();
    action(contextMenu.item);
  }

  // Patch only the affected IDs. A read already in progress needs the same
  // change when it resolves. A newer list from the backend takes precedence.
  async function changeHistory(kind: MediaItem["kind"], write: () => Promise<void>, change: HistoryChange) {
    const read = reads.current[kind];
    await write();
    if (read !== reads.current[kind] && reads.current[kind].applied) return;
    if (read === reads.current[kind]) read.pending?.push(change);
    if (kind === "snapshot") {
      const next = change(snapshotsRef.current ?? []);
      snapshotsRef.current = next;
      setSnapshots(next);
    } else {
      const next = change(recordingsRef.current);
      recordingsRef.current = next;
      setRecordings(next);
    }
  }

  async function remove(ids: string[]) {
    if (!ids.length || deletingRef.current) return false;
    deletingRef.current = true;
    setDeleting(true);
    try {
      if (activeRef.current) {
        setLeaving(new Set(ids));
        await wait(DURATION.fade);
      }
      const all = items ?? [];
      const idSet = new Set(ids);
      const snapIds: string[] = [];
      const recIds: string[] = [];
      for (const item of all) {
        if (!idSet.has(item.id)) continue;
        if (item.kind === "snapshot") snapIds.push(item.id);
        else if (item.managed !== false) recIds.push(item.id);
      }
      if (activeRef.current) flip.capture();
      const deleteGroup = async (kind: MediaItem["kind"], group: string[]) => {
        if (!group.length) return;
        const removeGroup = kind === "snapshot" ? deleteSnapshots : deleteRecordings;
        const removed = new Set(group);
        await changeHistory(kind, () => removeGroup(group), (records) => records.filter((r) => !removed.has(r.id)));
      };
      const results = await Promise.allSettled([deleteGroup("snapshot", snapIds), deleteGroup("recording", recIds)]);
      for (const result of results) if (result.status === "rejected") throw result.reason;
      setLeaving(new Set());
      setSelected((current) => new Set([...current].filter((id) => !idSet.has(id))));
      const removedCount = snapIds.length + recIds.length;
      if (removedCount > 0) {
        void pageCache.trash.invalidate();
        notify(t(removedCount === 1 ? "已将 1 项移入回收站" : "已将 {count} 项移入回收站", { count: removedCount }));
      }
      return true;
    } catch (error) {
      setLeaving(new Set());
      notify(errorText(error), "error");
      return false;
    } finally {
      deletingRef.current = false;
      setDeleting(false);
      setDeleteIds(null);
    }
  }

  async function revealFolder() {
    try {
      await openSnapshotsDir();
    } catch (error) {
      notify(errorText(error), "error");
    }
  }

  async function copyRecognized(item: MediaItem) {
    try {
      await copyImageText(item.id);
      notify(t("识别文字已复制"));
    } catch (error) { notify(errorText(error), "error"); }
  }

  function copyItem(item: MediaItem) {
    void copySnapshot(item.id)
      .then((message) => notify(message))
      .catch((error) => notify(errorText(error), "error"));
  }

  async function flagItem(item: MediaItem, flag: "pinned" | "favorite") {
    const next = { favorite: !!item.favorite, pinned: !!item.pinned, [flag]: !item[flag] };
    try {
      await changeHistory(
        item.kind,
        () => setMediaFlags(item.kind, item.id, next.favorite, next.pinned),
        (records) => records.map((record) => record.id === item.id ? { ...record, ...next } : record),
      );
      setHoverAnchor((current) => current?.item.id === item.id
        ? { ...current, item: { ...current.item, ...next } } : current);
    } catch (error) { notify(errorText(error), "error"); }
  }

  function deleteItem(item: MediaItem) {
    setDeleteIds(selecting && selected.has(item.id) ? [...selected] : [item.id]);
  }

  function pinItem(item: MediaItem) {
    void pinSnapshot(item.id).catch((error) => notify(errorText(error), "error"));
  }

  const tileShortcut = useEffectEvent((event: KeyboardEvent) => {
    if (!active || selecting || previewId || confirming || contextMenu || event.defaultPrevented
      || event.repeat || event.isComposing || event.altKey || event.shiftKey) return;
    const key = event.key.toLowerCase();
    const copy = event.ctrlKey || event.metaKey;
    if (copy ? key !== "c" : !["f", "p", "delete", "backspace"].includes(key)) return;
    const focused = document.activeElement;
    const editable = "input, textarea, select, [contenteditable], [role=textbox]";
    if (focused?.closest(editable) || (event.target instanceof HTMLElement && event.target.closest(editable))
      || window.getSelection()?.toString() || document.querySelector('[role="menu"], [role="dialog"], [role="alertdialog"]')) return;

    // Pointer enter and keyboard focus both update the preview. Prefer its current target
    // over the button that retained focus after a previous mouse click.
    const hover = hoveredTargetRef.current;
    const id = hover?.node.isConnected ? hover.id : focused?.closest<HTMLElement>(".tile-main[data-thumb-id]")?.dataset.thumbId;
    if (!id) return;
    const item = filtered.find((record) => record.id === id);
    if (!item || item.managed === false || ((copy || key === "p") && item.kind !== "snapshot")) return;
    event.preventDefault();
    if (copy) copyItem(item);
    else if (key === "p") pinItem(item);
    else if (key === "f") void flagItem(item, "favorite");
    else deleteItem(item);
  });
  useEffect(() => {
    if (!active) return;
    const onKey = (event: KeyboardEvent) => tileShortcut(event);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active]);

  const selectedBytes = useMemo(
    () => (items ?? []).filter((item) => selected.has(item.id)).reduce((sum, item) => sum + item.sizeBytes, 0),
    [items, selected],
  );

  const total = items?.length ?? 0;
  const selectableTotal = useMemo(() => (items ?? []).filter((item) => item.managed !== false).length, [items]);
  const clearHistory = useEffectEvent(async () => {
    const ids = (items ?? []).filter((item) => item.managed !== false).map((item) => item.id);
    if (!ids.length) return;
    if (await remove(ids)) exitSelecting();
  });
  useEffect(() => {
    pageCache.setClearSource("history", selectableTotal, deleting, clearHistory);
  }, [pageCache, selectableTotal, deleting]);
  useEffect(() => () => pageCache.resetClearSource("history"), [pageCache]);
  const previewRecords = filtered.length ? filtered : (items ?? []);
  const allDeleting = selectableTotal > 0 && deleteIds?.length === selectableTotal;
  const allVisibleSelected = visibleIds.length > 0 && selected.size >= visibleIds.length && visibleIds.every((id) => selected.has(id));
  const confirmDialog = usePresence(
    confirming
      ? {
          title: allDeleting
            ? t(selectableTotal === 1 ? "删除全部 1 项？" : "删除全部 {count} 项？", { count: selectableTotal })
            : t(deleteIds.length === 1 ? "删除选中的 1 项？" : "删除选中的 {count} 项？", { count: deleteIds.length }),
          label: t("删除 {count} 项", { count: deleteIds.length }),
        }
      : null,
  );

  const renderTile = useCallback(
    (item: MediaItem, box: { width: number; height: number }, slot: number) => {
      const isStatic = staggerDone || slot >= 12;
      return (
        <figure
          key={item.id}
          data-flip-key={item.id}
          style={
            isStatic
              ? { width: box.width, height: box.height }
              : { ...stagger(slot), width: box.width, height: box.height }
          }
          className={`shot ${isStatic ? "is-static" : ""} ${leaving.has(item.id) ? "is-leaving" : ""} ${fresh.has(item.id) ? "is-fresh" : ""}`}
        >
          <MediaTile
            item={item}
            recordingDir={settings.recordingDir || settings.saveDir}
            boxWidth={box.width}
            boxHeight={box.height}
            selecting={selecting && item.managed !== false}
            selected={selected.has(item.id)}
            onOpen={open}
            onMenu={openContextMenu}
            onHoverStart={handleHoverStart}
            onHoverMove={handleHoverMove}
            onHoverEnd={handleHoverEnd}
            onMeta={reportMeta}
          />
        </figure>
      );
    },
    [
      staggerDone,
      leaving,
      fresh,
      selecting,
      selected,
      open,
      openContextMenu,
      handleHoverStart,
      handleHoverMove,
      handleHoverEnd,
      reportMeta,
      settings.recordingDir,
      settings.saveDir,
    ],
  );

  const body = useMemo(() => {
    if (total === 0) {
      const shortcut = acceleratorOf(settings, "snapshot");
      const bound = shortcut && !settings.shortcutsPaused && !conflicts.includes(shortcut);
      return (
        <div className="empty mw-empty">
          <h2 className="empty-title">{t("还没有截图或窗口录屏")}</h2>
          {bound ? (
            <p className="empty-hint">
              <Keys value={shortcut} />
              <span>{t("截图后会自动留在这里")}</span>
            </p>
          ) : (
            <div className="empty-actions">
              <button type="button" className="btn btn-primary" onClick={() => navigate("shortcuts")}>
                {t("设置截图快捷键")}
              </button>
            </div>
          )}
        </div>
      );
    }
    if (filtered.length === 0) {
      return (
        <p className="empty-line mw-empty-line">
          {query.trim() ? t("没有含「{query}」的历史记录。", { query: query.trim() }) : t("没有符合筛选条件的记录。")}
          {query.trim() && <button type="button" className="link" onClick={() => { setFilter(defaultFilter); updateQuery(""); }}>{t("清除筛选")}</button>}
        </p>
      );
    }
    const virtualized = filtered.length > VIRTUALIZE_THRESHOLD && gridWidth > 0;
    const { top: winTop, bottom: winBottom } = scrollBounds(scrollBand, viewportHeight);
    return (
      <div className={`history-groups gallery ${selecting ? "is-selecting" : ""}`} ref={listRef}>
        {groupLayouts.map(({ group, layout, gridTop, startIndex }) => {
          let visibleRange;
          if (virtualized && layout) {
            const relTop = winTop - gridTop;
            const relBottom = winBottom - gridTop;
            if (relBottom < 0 || relTop > layout.totalHeight) {
              visibleRange = OFFSCREEN_VERTICAL_RANGE;
            } else {
              visibleRange = { top: Math.max(0, relTop), bottom: relBottom };
            }
          }
          return (
            <section className="day" key={group.key} aria-label={group.label}>
              <div className="day-label">
                <h2 className="day-title">{group.label}</h2>
              </div>
              <JustifiedGrid
                items={group.items}
                size={mediaItemSize}
                startIndex={startIndex}
                layout={gridWidth > 0 ? layout : undefined}
                visibleRange={visibleRange}
                render={renderTile}
              />
            </section>
          );
        })}
      </div>
    );
  }, [
    total,
    settings,
    conflicts,
    t,
    navigate,
    filtered.length,
    query,
    updateQuery,
    gridWidth,
    scrollBand,
    viewportHeight,
    selecting,
    groupLayouts,
    renderTile,
  ]);

  if (items === null) {
    return (
      <div className="mw-page">
        <Toolbar title={t("历史")} />
        <LoadingState text={t("正在读取历史记录…")} />
      </div>
    );
  }

  const selectAllLabel = allVisibleSelected ? t("全不选") : t("全选 {count} 项", { count: visibleIds.length });
  const deleteLabel = selected.size > 0 ? t("删除 {count} 项", { count: selected.size }) : t("删除");
  const toolbar = selecting ? (
    <Toolbar
      title={
        <>
          {t("已选 {count} 项", { count: selected.size })}
          {selected.size > 0 && <span className="mw-subtitle mono">{formatBytes(selectedBytes)}</span>}
        </>
      }
    >
      <button
        type="button"
        className="tb-btn"
        aria-label={selectAllLabel}
        title={selectAllLabel}
        disabled={visibleIds.length === 0}
        onClick={() => {
          if (allVisibleSelected) {
            const vis = new Set(visibleIds);
            setSelected(new Set([...selected].filter((id) => !vis.has(id))));
          } else {
            setSelected(new Set([...selected, ...visibleIds]));
          }
        }}
      >
        <CheckCheck aria-hidden="true" />
      </button>
      <button type="button" className="tb-btn" aria-label={t("取消")} title={t("取消")} onClick={exitSelecting}>
        <X aria-hidden="true" />
      </button>
      <button type="button" className="tb-btn is-danger" aria-label={deleteLabel} title={deleteLabel} disabled={selected.size === 0} onClick={() => setDeleteIds([...selected])}>
        <Trash2 aria-hidden="true" />
      </button>
    </Toolbar>
  ) : (
    <Toolbar title={t("历史")}>
      <SearchField active={active} value={query} onChange={updateQuery} label={t("搜索截图")} placeholder={textSearchAvailable ? t("搜索应用、日期或图中文字") : t("搜索应用名或日期")} />
      {active && items.length > 0 && <HistoryFilters value={filter} items={items} onChange={(next) => {
        setFilter(next);
        updateQuery(query);
      }} />}
      <button type="button" className="tb-btn" aria-label={t("打开快照文件夹")} title={t("打开快照文件夹")} onClick={() => void revealFolder()}>
        <FolderOpen aria-hidden="true" />
      </button>
    </Toolbar>
  );

  return (
    <div className="mw-page history-page">
      {toolbar}
      <div className="history-body">
        <div
          className="mw-scroll history-scroll"
          ref={scrollRef}
          role="region"
          aria-label={t("历史")}
          tabIndex={0}
          onScroll={handleScroll}
        >
          {body}
        </div>
      </div>

      {active && hoverAnchor && !selecting && !contextMenu && !confirming && !previewId && (
        <HoverPreview anchor={hoverAnchor} onMeta={reportMeta} />
      )}

      {active && contextMenu && (
        <Menu className="history-actions-menu" anchor={contextMenu.anchor} point={contextMenu.point} onClose={closeMenu} label={t("历史操作")}>
          {contextMenu.item.managed !== false && <MenuItem onSelect={() => menuAction(selectItem)}>
            {selecting ? t(selected.has(contextMenu.item.id) ? "取消选择" : "选择") : t("多选")}
          </MenuItem>}
          {contextMenu.item.kind === "snapshot" && <MenuItem onSelect={() => menuAction(copyItem)}>{t("复制")}</MenuItem>}
          {contextMenu.item.kind === "snapshot" && caps?.textRecognition?.available && (
            <MenuItem onSelect={() => menuAction(copyRecognized)}>{t("提取并复制文字")}</MenuItem>
          )}
          {contextMenu.item.kind === "snapshot" && <MenuItem onSelect={() => menuAction(pinItem)}>{t("贴到桌面")}</MenuItem>}
          {contextMenu.item.managed !== false && <>
            <MenuSeparator />
            <MenuItem onSelect={() => menuAction((item) => void flagItem(item, "favorite"))}>{contextMenu.item.favorite ? t("取消收藏") : t("收藏")}</MenuItem>
            <MenuItem onSelect={() => menuAction((item) => void flagItem(item, "pinned"))}>{contextMenu.item.pinned ? t("取消置顶") : t("置顶")}</MenuItem>
          </>}
          {contextMenu.item.kind === "recording" && <MenuItem onSelect={() => menuAction((item) => void openRecordingLocation(item.id).catch((e) => notify(errorText(e), "error")))}>{t("打开所在文件夹")}</MenuItem>}
          {contextMenu.item.managed !== false && <MenuSeparator />}
          {contextMenu.item.managed !== false && <MenuItem danger onSelect={() => menuAction(deleteItem)}>{t("删除")}</MenuItem>}
        </Menu>
      )}

      {active && previewId && (
        <PhotoViewer
          records={previewRecords}
          startId={previewId}
          onClose={() => {
            suppressHoverOnCloseRef.current = true;
            setPreviewId(null);
            window.setTimeout(() => {
              suppressHoverOnCloseRef.current = false;
            }, 0);
          }}
        />
      )}
      {active && confirmDialog.item && (
        <ConfirmDialog
          title={confirmDialog.item.title}
          body={t("可在资料库的回收站中恢复这些文件。")}
          confirmLabel={confirmDialog.item.label}
          busy={deleting || !deleteIds}
          leaving={confirmDialog.leaving}
          onCancel={() => !deleting && setDeleteIds(null)}
          onConfirm={() => deleteIds && void remove(deleteIds).then((removed) => removed && allDeleting && exitSelecting())}
        />
      )}
    </div>
  );
}
