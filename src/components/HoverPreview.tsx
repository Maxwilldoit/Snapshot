import { useEffect, useState } from "react";
import { Star } from "lucide-react";
import { createPortal } from "react-dom";
import { formatBytes, formatCalendarDate, formatClock, formatDuration } from "../lib/format";
import { useI18n } from "../lib/i18n";
import {
  appIconUrl,
  appNameIconUrl,
  clipboardImageUrl,
  clipboardThumbUrl,
  recordingUrl,
  snapshotUrl,
  thumbUrl,
  trashImageUrl,
  trashThumbUrl,
} from "../lib/media";
import type { MediaItem, RecordingMeta } from "../lib/mediaTimeline";

const imageSources = {
  snapshot: { thumb: thumbUrl, full: snapshotUrl },
  "clipboard-image": { thumb: clipboardThumbUrl, full: clipboardImageUrl },
  "trash-image": { thumb: trashThumbUrl, full: trashImageUrl },
};

export type LibraryImage = {
  id: string;
  kind: "clipboard-image" | "trash-image";
  width: number;
  height: number;
};

export type HoverPreviewAnchor = {
  item: MediaItem | LibraryImage;
  rect: { left: number; top: number; right: number; bottom: number; width: number; height: number };
  pointerX?: number;
  /** 列表右侧有操作按钮时，给它们留出空间。 */
  rightLimit?: number;
};

type HoverPreviewBox = {
  side: "left" | "right";
  left: number;
  top: number;
  cardWidth: number;
  padding: number;
  mediaWidth: number;
  mediaHeight: number;
  hasRealDims: boolean;
};

const MARGIN = 12;
const GAP = 12;
const RECORDING_FOOTER_H = 26;
const MIN_RECORDING_W = 228;
const MAX_CARD_W = 760;

/**
 * 计算悬停无损预览窗的左右方位与尺寸：
 * - 优先放在缩略图左/右空间更宽裕的一侧，严丝合缝避开被悬停卡片本身；
 * - 若单张超宽图占满整行，则放到远离鼠标指针的一侧，保证绝不遮挡光标；
 * - 小尺寸截图按 1:1 原始像素呈现不放大糊化，大图在可用空间内完整等比展示。
 */
export function computeHoverPreviewBox(
  anchor: HoverPreviewAnchor,
  viewport: { width: number; height: number },
): HoverPreviewBox {
  const vw = Math.max(320, Math.min(viewport.width, anchor.rightLimit ?? viewport.width));
  const vh = Math.max(240, viewport.height);
  const { item, rect } = anchor;
  const isRecording = item.kind === "recording";
  const padding = isRecording ? 6 : 4;
  const footerHeight = isRecording ? RECORDING_FOOTER_H : 0;
  const minCardWidth = isRecording ? MIN_RECORDING_W : 0;

  const rightSpace = vw - rect.right - GAP - MARGIN;
  const leftSpace = rect.left - GAP - MARGIN;
  const tileSideAvailable = Math.max(rightSpace, leftSpace) >= 260;

  let side: "left" | "right";
  let availWidth: number;
  if (tileSideAvailable) {
    side = rightSpace >= leftSpace ? "right" : "left";
    availWidth = Math.min(MAX_CARD_W, side === "right" ? rightSpace : leftSpace);
  } else {
    const px = anchor.pointerX ?? (rect.left + rect.right) / 2;
    const rightFromCursor = vw - px - 24 - MARGIN;
    const leftFromCursor = px - 24 - MARGIN;
    side = rightFromCursor >= leftFromCursor ? "right" : "left";
    availWidth = Math.max(
      minCardWidth,
      Math.min(MAX_CARD_W, Math.floor(vw * 0.56), side === "right" ? rightFromCursor : leftFromCursor),
    );
  }

  const isPlaceholderRecording = isRecording && item.width <= 16 && item.height <= 9;
  const hasRealDims = !isPlaceholderRecording && item.width > 0 && item.height > 0;
  const natW = isPlaceholderRecording ? 1280 : Math.max(1, item.width || 1280);
  const natH = isPlaceholderRecording ? 720 : Math.max(1, item.height || 800);

  const maxMediaW = Math.max(1, availWidth - padding * 2);
  const maxMediaH = Math.max(1, vh - MARGIN * 2 - footerHeight - padding * 2);
  const scale = Math.min(maxMediaW / natW, maxMediaH / natH, 1);
  const mediaWidth = Math.max(isRecording ? 48 : 1, Math.round(natW * scale));
  const mediaHeight = Math.max(isRecording ? 36 : 1, Math.round(natH * scale));
  const cardWidth = Math.max(minCardWidth, mediaWidth + padding * 2);
  const cardHeight = mediaHeight + padding * 2 + footerHeight;

  let left: number;
  if (tileSideAvailable) {
    left = side === "right" ? rect.right + GAP : rect.left - GAP - cardWidth;
    left = Math.max(MARGIN, Math.min(vw - MARGIN - cardWidth, left));
  } else {
    left = side === "right" ? vw - MARGIN - cardWidth : MARGIN;
  }

  const centerY = (rect.top + rect.bottom) / 2;
  const top = Math.max(MARGIN, Math.min(vh - MARGIN - cardHeight, centerY - cardHeight / 2));

  return {
    side,
    left: Math.round(left),
    top: Math.round(top),
    cardWidth,
    padding,
    mediaWidth,
    mediaHeight,
    hasRealDims,
  };
}

function RecordingFooter({ item, hasRealDims }: { item: MediaItem; hasRealDims: boolean }) {
  const { language, t } = useI18n();
  const [iconFailed, setIconFailed] = useState(false);
  const specs = [];
  if (hasRealDims) specs.push(`${item.width} × ${item.height}`);
  if (item.durationMs != null) specs.push(formatDuration(item.durationMs));
  specs.push("MP4", formatBytes(item.sizeBytes));

  return (
    <div className="hover-preview-foot mono">
      <span className="hover-preview-lead">
        {item.favorite && (
          <Star className="preview-favorite" size={12} fill="currentColor" role="img" aria-label={t("已收藏")} />
        )}
        {!iconFailed && (
          <img
            className="hover-preview-app-icon"
            src={item.appId ? appIconUrl(item.appId, 16) : appNameIconUrl(item.appName, 16)}
            alt=""
            decoding="async"
            onError={() => setIconFailed(true)}
          />
        )}
        <span className="hover-preview-specs">{specs.join(" · ")}</span>
      </span>
      <time className="hover-preview-time" dateTime={new Date(item.createdAt).toISOString()}>
        {formatCalendarDate(item.createdAt, Date.now(), language)} {formatClock(item.createdAt)}
      </time>
    </div>
  );
}

export function HoverPreview({
  anchor,
  onMeta,
}: {
  anchor: HoverPreviewAnchor;
  onMeta?: (id: string, meta: RecordingMeta) => void;
}) {
  const { t } = useI18n();
  const [loadedId, setLoadedId] = useState<string | null>(null);
  const [viewport, setViewport] = useState(() => ({
    width: typeof window !== "undefined" ? window.innerWidth : 960,
    height: typeof window !== "undefined" ? window.innerHeight : 600,
  }));

  useEffect(() => {
    const onResize = () => setViewport({ width: window.innerWidth, height: window.innerHeight });
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const { item } = anchor;
  const { kind } = item;
  const isRecording = kind === "recording";
  const box = computeHoverPreviewBox(anchor, viewport);
  const fullLoaded = loadedId === item.id;

  return createPortal(
    <div
      className="hover-preview"
      data-side={box.side}
      role="tooltip"
      aria-label={isRecording ? undefined : t("图片 {width} × {height}", { width: item.width, height: item.height })}
      style={{ left: box.left, top: box.top, width: box.cardWidth, padding: box.padding }}
    >
      <div className="hover-preview-stage" style={{ height: box.mediaHeight }}>
        {isRecording ? (
          <video
            key={item.id}
            className="hover-preview-video"
            src={recordingUrl(item.id)}
            style={{ width: box.mediaWidth, height: box.mediaHeight }}
            autoPlay
            muted
            loop
            playsInline
            preload="auto"
            onLoadedMetadata={(event) => {
              const video = event.currentTarget;
              if (video.videoWidth > 0 && video.videoHeight > 0) {
                onMeta?.(item.id, {
                  width: video.videoWidth,
                  height: video.videoHeight,
                  durationMs: Number.isFinite(video.duration) ? Math.round(video.duration * 1000) : item.durationMs ?? 0,
                });
              }
            }}
          />
        ) : (
          <>
            <img
              className="hover-preview-thumb"
              src={imageSources[kind].thumb(item.id)}
              alt=""
              style={{ width: box.mediaWidth, height: box.mediaHeight }}
              decoding="sync"
            />
            <img
              key={item.id}
              className={`hover-preview-full ${fullLoaded ? "is-loaded" : ""}`}
              src={imageSources[kind].full(item.id)}
              alt=""
              style={{ width: box.mediaWidth, height: box.mediaHeight }}
              decoding="async"
              onLoad={() => setLoadedId(item.id)}
            />
          </>
        )}
      </div>
      {isRecording && <RecordingFooter key={item.id} item={item} hasRealDims={box.hasRealDims} />}
    </div>,
    document.body,
  );
}
