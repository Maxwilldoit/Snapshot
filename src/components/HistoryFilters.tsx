import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ChevronRight, ListFilter, X } from "lucide-react";
import { Menu, MenuItem, MenuSeparator, useMenuAnchor } from "./Menu";
import { errorText, useApp } from "../app/context";
import { historyStorage, clearThumbnails } from "../lib/backend";
import { useI18n } from "../lib/i18n";
import { clearRecordingCovers } from "../lib/recordingCover";
import { formatBytes } from "../lib/format";
import type { MediaItem } from "../lib/mediaTimeline";

export type HistoryFilter = {
  kind: "all" | MediaItem["kind"];
  favorites: boolean;
  pinned: boolean;
  source: string | null;
  largest: boolean;
};
export const defaultFilter: HistoryFilter = {
  kind: "all",
  favorites: false,
  pinned: false,
  source: null,
  largest: false,
};

function Storage({ items, back }: { items: MediaItem[]; back: () => void }) {
  const { t } = useI18n();
  const { notify } = useApp();
  const [usage, setUsage] = useState<Awaited<ReturnType<typeof historyStorage>>>();
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let current = true;
    historyStorage()
      .then((next) => {
        if (current) setUsage(next);
      })
      .catch((error) => notify(errorText(error), "error"));
    return () => {
      current = false;
    };
  }, []);
  const bytes = { snapshot: 0, recording: 0 };
  for (const item of items) if (item.managed !== false) bytes[item.kind] += item.sizeBytes;
  const clear = async () => {
    setBusy(true);
    try {
      await clearThumbnails();
      clearRecordingCovers();
      setUsage(await historyStorage());
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <MenuItem onSelect={back}>{t("返回筛选")}</MenuItem>
      <MenuSeparator />
      <dl className="history-usage">
        {[
          [t("截图文件"), bytes.snapshot],
          [t("窗口录屏文件"), bytes.recording],
          [t("回收站"), usage?.trash],
          [t("缩略图"), usage?.thumbnails],
          [t("文字索引"), usage?.ocr],
        ].map(([label, size]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{typeof size === "number" ? formatBytes(size) : "…"}</dd>
          </div>
        ))}
      </dl>
      <MenuSeparator />
      <MenuItem disabled={busy || !usage?.thumbnails} onSelect={() => void clear()}>
        {t("清理缩略图缓存")}
      </MenuItem>
    </>
  );
}

export function HistoryFilters({
  value,
  onChange,
  items,
}: {
  value: HistoryFilter;
  onChange: (value: HistoryFilter) => void;
  items: MediaItem[];
}) {
  const { t } = useI18n();
  const menu = useMenuAnchor();
  const [view, setView] = useState<"filter" | "storage" | "sources">("filter");
  const showSources = menu.open && view === "sources";
  const sources = useMemo(() => {
    if (!showSources) return [];
    const names = new Set(items.map((item) => item.appName).filter(Boolean));
    return [...names].sort(new Intl.Collator(undefined, { numeric: true }).compare);
  }, [items, showSources]);
  const [parent, setParent] = useState<"storage" | "sources" | null>(null);
  const openSubmenu = (name: "storage" | "sources") => {
    setParent(name);
    setView(name);
  };
  const back = useCallback(() => setView("filter"), []);
  const summary = [
    value.source, value.kind !== "all" && t(value.kind === "snapshot" ? "仅截图" : "仅窗口录屏"),
    value.favorites && t("仅收藏"), value.pinned && t("仅置顶"), value.largest && t("大文件优先"),
  ].filter(Boolean).join(" · ");
  const choose = (patch: Partial<HistoryFilter>) => {
    onChange({ ...value, ...patch });
    if (showSources) back();
  };
  const clear = () => {
    menu.close();
    trigger.current?.focus();
    onChange(defaultFilter);
  };
  const trigger = useRef<HTMLButtonElement>(null);
  return (
    <>
      {summary && (
        <button type="button" className="history-filter-summary" title={summary} aria-label={t("清除筛选")} onClick={clear}>
          <span>{summary}</span><X size={12} aria-hidden="true" />
        </button>
      )}
      <button
        type="button"
        className="tb-btn"
        ref={trigger}
        aria-description={summary || undefined}
        aria-label={t("筛选与排序")}
        title={t("筛选与排序")}
        aria-expanded={menu.open}
        aria-haspopup="menu"
        style={summary ? { color: "var(--accent)" } : undefined}
        onClick={(e) => {
          setParent(null);
          back();
          menu.toggle(e.currentTarget);
        }}
      >
        <ListFilter aria-hidden="true" />
      </button>
      {menu.open && (
        <Menu key={view} anchor={menu.anchor} onClose={menu.close} onBack={view === "filter" ? undefined : back} label={t("筛选与排序")}>
          {showSources ? (
            <>
              <MenuItem onSelect={back}>{t("返回筛选")}</MenuItem>
              <MenuSeparator />
              <MenuItem checked={!value.source} onSelect={() => choose({ source: null })}>
                {t("全部来源")}
              </MenuItem>
              {sources.map((name) => (
                <MenuItem key={name} checked={name === value.source} onSelect={() => choose({ source: name })}>
                  {name}
                </MenuItem>
              ))}
            </>
          ) : view === "storage" ? (
            <Storage items={items} back={back} />
          ) : (
            <>
              <MenuItem checked={value.kind === "all"} onSelect={() => choose({ kind: "all" })}>
                {t("全部类型")}
              </MenuItem>
              <MenuItem checked={value.kind === "snapshot"} onSelect={() => choose({ kind: "snapshot" })}>
                {t("仅截图")}
              </MenuItem>
              <MenuItem checked={value.kind === "recording"} onSelect={() => choose({ kind: "recording" })}>
                {t("仅窗口录屏")}
              </MenuItem>
              <MenuSeparator />
              <MenuItem checked={value.favorites} onSelect={() => choose({ favorites: !value.favorites })}>
                {t("仅收藏")}
              </MenuItem>
              <MenuItem checked={value.pinned} onSelect={() => choose({ pinned: !value.pinned })}>
                {t("仅置顶")}
              </MenuItem>
              <MenuItem
                trailing={<ChevronRight size={13} aria-hidden="true" />}
                submenu
                returnFocus={parent === "sources"}
                onSelect={() => openSubmenu("sources")}
              >
                {value.source ? t("来源应用 · {app}", { app: value.source }) : t("来源应用")}
              </MenuItem>
              <MenuSeparator />
              <MenuItem checked={value.largest} onSelect={() => choose({ largest: !value.largest })}>
                {t("大文件优先")}
              </MenuItem>
              <MenuItem
                trailing={<ChevronRight size={13} aria-hidden="true" />}
                submenu
                returnFocus={parent === "storage"}
                onSelect={() => openSubmenu("storage")}
              >
                {t("空间占用")}
              </MenuItem>
              {summary && <MenuItem onSelect={clear}>{t("清除筛选")}</MenuItem>}
            </>
          )}
        </Menu>
      )}
    </>
  );
}
