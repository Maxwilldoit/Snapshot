import { memo, useEffect, useRef, useState } from "react";
import { Film, Star } from "lucide-react";
import { requestRecordingCover } from "../lib/recordingCover";
import { thumbUrl } from "../lib/media";
import { formatDuration } from "../lib/format";
import { useI18n } from "../lib/i18n";
import type { MediaItem, RecordingMeta } from "../lib/mediaTimeline";

function RecordingCover({ cacheKey, id, onMeta }: {
  cacheKey: string;
  id: string;
  onMeta?: (id: string, meta: RecordingMeta) => void;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const [src, setSrc] = useState<string>();
  useEffect(() => {
    let url: string | undefined;
    let cancel: (() => void) | undefined;
    let observer: IntersectionObserver | undefined;
    const load = () => {
      if (cancel) return;
      cancel = requestRecordingCover(cacheKey, id, (cover) => {
        observer?.disconnect();
        if (!cover) return;
        const { blob, ...meta } = cover;
        url = URL.createObjectURL(blob);
        setSrc(url);
        onMeta?.(id, meta);
      });
    };
    if (typeof IntersectionObserver !== "undefined") {
      observer = new IntersectionObserver(([entry]) => {
        if (entry.isIntersecting) load();
        else {
          cancel?.();
          cancel = undefined;
        }
      }, { rootMargin: "240px" });
    }
    if (observer) observer.observe(ref.current!);
    else load();
    return () => {
      observer?.disconnect();
      cancel?.();
      if (url) URL.revokeObjectURL(url);
    };
  }, [cacheKey, id, onMeta]);
  return src ? <img src={src} alt="" draggable={false} /> : <span className="tile-video-placeholder" ref={ref}><Film size={18} aria-hidden="true" /></span>;
}

export const MediaTile = memo(function MediaTile({
  item,
  recordingDir,
  boxWidth,
  boxHeight,
  selecting = false,
  selected = false,
  onOpen,
  onMenu,
  onHoverStart,
  onHoverMove,
  onHoverEnd,
  onMeta,
}: {
  item: MediaItem;
  recordingDir?: string;
  boxWidth?: number;
  boxHeight?: number;
  selecting?: boolean;
  selected?: boolean;
  onOpen: (item: MediaItem, event: React.MouseEvent) => void;
  onMenu: (item: MediaItem, anchor: HTMLElement, point: { x: number; y: number }) => void;
  onHoverStart?: (item: MediaItem, anchor: HTMLElement, pointerX?: number) => void;
  onHoverMove?: (pointerX: number) => void;
  onHoverEnd?: (item: MediaItem) => void;
  onMeta?: (id: string, meta: RecordingMeta) => void;
}) {
  const { t } = useI18n();
  const [failed, setFailed] = useState(false);
  const isRecording = item.kind === "recording";
  const coverKey = isRecording ? JSON.stringify([recordingDir, item.id, item.fileName, item.sizeBytes, item.createdAt]) : "";
  const rawRatio = item.width > 0 && item.height > 0 ? item.width / item.height : 16 / 9;
  const narrow = rawRatio < 0.34 || (typeof boxWidth === "number" && boxWidth < 52);
  const label = item.appName;

  function openMenu(anchor: HTMLElement, point?: { x: number; y: number }) {
    const box = anchor.getBoundingClientRect();
    onMenu(item, anchor, point ?? { x: box.left + Math.min(20, box.width / 2), y: box.top + Math.min(20, box.height / 2) });
  }

  const sizeStyle = typeof boxWidth === "number" && typeof boxHeight === "number"
    ? { width: boxWidth, height: boxHeight }
    : undefined;
  const selectable = selecting && item.managed !== false;

  return (
    <div
      className={`tile ${selected ? "is-selected" : ""} ${selectable ? "is-selecting" : ""} ${narrow ? "is-narrow" : ""} ${failed ? "is-failed" : ""}`}
      style={sizeStyle}
    >
      <button
        type="button"
        className="tile-main"
        data-thumb-id={item.id}
        aria-label={selectable ? t("选择：{label}", { label }) : t(isRecording ? "播放：{label}" : "标注：{label}", { label })}
        aria-keyshortcuts={selecting || item.managed === false ? "Shift+F10" : isRecording ? "Shift+F10 F Delete Backspace" : "Shift+F10 F P Delete Backspace Control+C Meta+C"}
        aria-pressed={selectable ? selected : undefined}
        onClick={(event) => onOpen(item, event)}
        onPointerEnter={(event) => {
          if (event.pointerType !== "touch") onHoverStart?.(item, event.currentTarget, event.clientX);
        }}
        onPointerMove={(event) => {
          if (event.pointerType !== "touch") onHoverMove?.(event.clientX);
        }}
        onPointerLeave={() => onHoverEnd?.(item)}
        onFocus={(event) => {
          try {
            if (event.currentTarget.matches(":focus-visible")) onHoverStart?.(item, event.currentTarget);
          } catch { /* unsupported selector */ }
        }}
        onBlur={() => onHoverEnd?.(item)}
        onContextMenu={(event) => {
          event.preventDefault();
          openMenu(event.currentTarget, event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : undefined);
        }}
        onKeyDown={(event) => {
          if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
          event.preventDefault();
          openMenu(event.currentTarget);
        }}
      >
        <span className="tile-preview">
          {isRecording ? (
            <RecordingCover key={coverKey} cacheKey={coverKey} id={item.id} onMeta={onMeta} />
          ) : (
            !failed && (
              <img src={thumbUrl(item.id)} alt="" decoding="sync" draggable={false} onError={() => setFailed(true)} />
            )
          )}
          {item.favorite && <span className="tile-favorite" role="img" aria-label={t("已收藏")}><Star size={12} fill="currentColor" /></span>}
          {isRecording && item.durationMs != null && (
            <span className="tile-duration mono">{formatDuration(item.durationMs)}</span>
          )}
        </span>
      </button>
    </div>
  );
});
