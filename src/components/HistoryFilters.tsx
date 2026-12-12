import { useEffect, useState } from "react";
import { ListFilter } from "lucide-react";
import { Menu, MenuItem, MenuSeparator, useMenuAnchor } from "./Menu";
import { errorText, useApp } from "../app/context";
import { historyStorage, clearThumbnails } from "../lib/backend";
import { useI18n } from "../lib/i18n";
import { formatBytes } from "../lib/format";
import type { MediaItem } from "../lib/mediaTimeline";

export type HistoryFilter = {
  kind: "all" | MediaItem["kind"];
  favorites: boolean;
  largest: boolean;
};
export const defaultFilter: HistoryFilter = { kind: "all", favorites: false, largest: false };

function Storage({ items, back }: { items: MediaItem[]; back: () => void }) {
  const { t } = useI18n();
  const { notify } = useApp();
  const [usage, setUsage] = useState<Awaited<ReturnType<typeof historyStorage>>>();
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let current = true;
    historyStorage().then((next) => { if (current) setUsage(next); })
      .catch((error) => notify(errorText(error), "error"));
    return () => { current = false; };
  }, []);
  const bytes = { snapshot: 0, recording: 0 };
  for (const item of items) if (item.managed !== false) bytes[item.kind] += item.sizeBytes;
  const clear = async () => {
    setBusy(true);
    try {
      await clearThumbnails();
      setUsage(await historyStorage());
    } catch (error) { notify(errorText(error), "error"); }
    finally { setBusy(false); }
  };
  return <>
    <MenuItem onSelect={back}>{t("返回筛选")}</MenuItem>
    <MenuSeparator />
    <dl className="history-usage">
      {[[t("截图"), bytes.snapshot], [t("录屏"), bytes.recording], [t("回收站"), usage?.trash],
        [t("缩略图"), usage?.thumbnails], [t("文字索引"), usage?.ocr]].map(([label, size]) =>
          <div key={label}><dt>{label}</dt><dd>{typeof size === "number" ? formatBytes(size) : "…"}</dd></div>)}
    </dl>
    <MenuSeparator />
    <MenuItem disabled={busy || !usage?.thumbnails} onSelect={() => void clear()}>{t("清理缩略图缓存")}</MenuItem>
  </>;
}

export function HistoryFilters({value, onChange, items}: {
  value: HistoryFilter; onChange: (value: HistoryFilter) => void; items: MediaItem[];
}) {
  const { t } = useI18n();
  const menu = useMenuAnchor();
  const [storage, setStorage] = useState(false);
  const changed = value.kind !== "all" || value.favorites || value.largest;
  const choose = (patch: Partial<HistoryFilter>) => {
    onChange({ ...value, ...patch });
    menu.anchor?.focus();
    menu.close();
  };
  return <>
    <button type="button" className="tb-btn" aria-label={t("筛选与排序")} title={t("筛选与排序")}
      aria-expanded={menu.open} aria-haspopup="menu" style={changed ? {color:"var(--accent)"} : undefined}
      onClick={(e) => { setStorage(false); menu.toggle(e.currentTarget); }}><ListFilter aria-hidden="true" /></button>
    {menu.open && <Menu key={String(storage)} anchor={menu.anchor} onClose={menu.close} label={t("筛选与排序")}>
      {storage ? <Storage items={items} back={() => setStorage(false)} /> : <>
        <MenuItem checked={value.kind === "all"} onSelect={() => choose({kind:"all"})}>{t("全部类型")}</MenuItem>
        <MenuItem checked={value.kind === "snapshot"} onSelect={() => choose({kind:"snapshot"})}>{t("仅截图")}</MenuItem>
        <MenuItem checked={value.kind === "recording"} onSelect={() => choose({kind:"recording"})}>{t("仅录屏")}</MenuItem>
        <MenuSeparator />
        <MenuItem checked={value.favorites} onSelect={() => choose({favorites:!value.favorites})}>{t("仅收藏")}</MenuItem>
        <MenuItem checked={value.largest} onSelect={() => choose({largest:!value.largest})}>{t("大文件优先")}</MenuItem>
        <MenuSeparator />
        <MenuItem onSelect={() => setStorage(true)}>{t("空间占用")}</MenuItem>
        {changed && <MenuItem onSelect={() => choose(defaultFilter)}>{t("清除筛选")}</MenuItem>}
      </>}
    </Menu>}
  </>;
}
