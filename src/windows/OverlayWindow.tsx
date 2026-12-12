import { useEffect, useEffectEvent, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { getCurrentWindow, PhysicalSize } from "@tauri-apps/api/window";
import { Lock, Unlock, X } from "lucide-react";
import { snapshotUrl } from "../lib/media";
import { useI18n, useWindowTitle } from "../lib/i18n";
import "./overlay.css";

const native = getCurrentWindow();
const clamp = (n: number, max: number) => Math.max(0, Math.min(n, max));
type Point = { x: number; y: number };

function RegionWindow() {
  const { t } = useI18n();
  useWindowTitle(t("区域截图"));
  const image = useRef<HTMLImageElement>(null);
  const start = useRef<Point | null>(null);
  const [pointer, setPointer] = useState<Point | null>(null);
  const [adjusting, setAdjusting] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const busy = useRef(false);
  const shown = useRef(false);
  const origin = start.current;
  const box =
    origin && pointer
      ? {
          left: Math.min(pointer.x, origin.x),
          top: Math.min(pointer.y, origin.y),
          width: Math.abs(pointer.x - origin.x),
          height: Math.abs(pointer.y - origin.y),
        }
      : null;
  const scaleX = loaded && innerWidth > 0 ? (image.current?.naturalWidth ?? 0) / innerWidth : 0;
  const scaleY = loaded && innerHeight > 0 ? (image.current?.naturalHeight ?? 0) / innerHeight : 0;
  function commit(end: Point) {
    const from = start.current;
    if (busy.current || !from || !scaleX || !scaleY) return;
    if (Math.abs(end.x - from.x) * scaleX < 1 || Math.abs(end.y - from.y) * scaleY < 1) {
      start.current = null;
      setAdjusting(false);
      setPointer(null);
      return;
    }
    busy.current = true;
    void invoke("finish_region", {
      coords: [from.x / innerWidth, from.y / innerHeight, end.x / innerWidth, end.y / innerHeight],
    }).catch(() => native.close());
  }
  const keyboard = useEffectEvent((event: KeyboardEvent) => {
    if (event.key === "Escape") void native.close();
    if (!pointer || !start.current || !scaleX || !scaleY) return;
    if (event.key === "Enter") commit(pointer);
    if (event.key.startsWith("Arrow")) {
      event.preventDefault();
      setAdjusting(true);
      const dx = Number(event.key === "ArrowRight") - Number(event.key === "ArrowLeft");
      const dy = Number(event.key === "ArrowDown") - Number(event.key === "ArrowUp");
      setPointer({
        x: clamp(pointer.x + dx / scaleX, innerWidth),
        y: clamp(pointer.y + dy / scaleY, innerHeight),
      });
    }
  });
  useEffect(() => {
    const cancel = () => {
      if (shown.current && !busy.current) void native.close();
    };
    window.addEventListener("keydown", keyboard);
    window.addEventListener("blur", cancel);
    return () => {
      window.removeEventListener("keydown", keyboard);
      window.removeEventListener("blur", cancel);
    };
  }, []);
  return (
    <main
      className="region-view"
      onContextMenu={(event) => {
        event.preventDefault();
        void native.close();
      }}
      onPointerDown={(event) => {
        if (event.button !== 0 || busy.current || !loaded) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        start.current = { x: event.clientX, y: event.clientY };
        setPointer(start.current);
        setAdjusting(false);
      }}
      onPointerMove={(event) => {
        if (start.current && !adjusting)
          setPointer({ x: clamp(event.clientX, innerWidth), y: clamp(event.clientY, innerHeight) });
      }}
      onPointerCancel={() => {
        start.current = null;
        setAdjusting(false);
        setPointer(null);
      }}
      onPointerUp={(event) => {
        if (event.button !== 0 || !start.current || adjusting) return;
        if (event.shiftKey) {
          setPointer({ x: clamp(event.clientX, innerWidth), y: clamp(event.clientY, innerHeight) });
          setAdjusting(true);
          return;
        }
        commit({ x: clamp(event.clientX, innerWidth), y: clamp(event.clientY, innerHeight) });
      }}
    >
      <img
        draggable={false}
        src={convertFileSrc("region/" + native.label, "media")}
        alt=""
        ref={image}
        onLoad={() => {
          setLoaded(true);
          void invoke("show_overlay")
            .then(() => {
              shown.current = true;
            })
            .catch(() => native.close());
        }}
        onError={() => void native.close()}
      />
      {box ? (
        <>
          <div className="region-outline" style={box} />
          <div
            className="region-size"
            style={{ top: Math.max(8, box.top - 34), left: clamp(box.left, innerWidth - 150) }}
          >
            {Math.round((box.left + box.width) * scaleX) - Math.round(box.left * scaleX)} ×{" "}
            {Math.round((box.top + box.height) * scaleY) - Math.round(box.top * scaleY)}
          </div>
        </>
      ) : (
        <div className="region-dim" />
      )}
      {(!box || adjusting) && (
        <div className="region-guide">
          {adjusting ? t("方向键微调 · Enter 截图 · Esc 取消") : t("拖动截图 · 按住 Shift 松手微调 · Esc 取消")}
        </div>
      )}
    </main>
  );
}

function PinWindow() {
  const { t } = useI18n();
  useWindowTitle(t("桌面贴图"));
  const [locked, setLocked] = useState(false);
  const [opacity, setOpacity] = useState(1);
  const ratio = useRef(0);
  const zoom = useRef<{ edge: number; initialLogical: number; dpr: number } | null>(null);
  const pending = useRef(0);
  useEffect(() => {
    const keyboard = (e: KeyboardEvent) => {
      if (e.key === "Escape") void native.close();
      if (e.key.toLowerCase() === "l") setLocked((was) => !was);
    };
    window.addEventListener("keydown", keyboard);
    return () => {
      window.removeEventListener("keydown", keyboard);
      cancelAnimationFrame(pending.current);
    };
  }, []);
  return (
    <main
      className="pin-view"
      onWheel={(event) => {
        if (locked) return;
        if (event.altKey) {
          setOpacity((n) => Math.max(0.15, Math.min(1, n - event.deltaY * 0.003)));
          return;
        }
        // 用长边的物理像素累积缩放。短边可以小于 72，细长贴图就不会在缩小时跳大；
        // 跨不同缩放倍率的显示器拖动后按当前像素比同步长边，避免滚轮第一下跳变。
        const r = ratio.current;
        if (!(r > 0) || !Number.isFinite(r)) return;
        const dpr = devicePixelRatio || 1;
        const wide = r >= 1;
        if (!zoom.current) {
          const initialLogical = wide ? innerWidth : innerHeight;
          zoom.current = { edge: initialLogical * dpr, initialLogical, dpr };
        } else if (zoom.current.dpr !== dpr) {
          zoom.current = {
            ...zoom.current,
            edge: zoom.current.edge * (dpr / zoom.current.dpr),
            dpr,
          };
        }
        const { edge, initialLogical } = zoom.current;
        const minimum = Math.min(72, initialLogical * dpr);
        const requested = edge * Math.exp(-event.deltaY * 0.002);
        const next = Math.max(minimum, Math.min(Math.max(4096, edge), requested));
        if (next === edge) return;
        zoom.current.edge = next;
        cancelAnimationFrame(pending.current);
        pending.current = requestAnimationFrame(() => {
          const long = Math.max(1, Math.round(next));
          const short = Math.max(1, Math.round(wide ? next / r : next * r));
          void native.setSize(wide ? new PhysicalSize(long, short) : new PhysicalSize(short, long));
        });
      }}
    >
      <img
        src={snapshotUrl(native.label.slice(4))}
        alt={t("桌面贴图")}
        style={{ opacity }}
        draggable={false}
        onMouseDown={(event) => {
          if (!locked && event.button === 0) void native.startDragging();
        }}
        onError={() => void native.close()}
        onLoad={(event) => {
          const { naturalWidth, naturalHeight } = event.currentTarget;
          if (naturalWidth > 0 && naturalHeight > 0) {
            ratio.current = naturalWidth / naturalHeight;
          }
          void invoke("show_overlay").catch(() => native.close());
        }}
      />
      <div className="pin-controls">
        <button
          type="button"
          onClick={() => setLocked(!locked)}
          aria-pressed={locked}
          aria-label={t("锁定贴图")}
          title={t("锁定贴图 · 滚轮缩放 · Alt + 滚轮调整透明度")}
        >
          {locked ? <Lock /> : <Unlock />}
        </button>
        <button type="button" onClick={() => void native.close()} aria-label={t("关闭")}>
          <X />
        </button>
      </div>
    </main>
  );
}

export default function OverlayWindow() {
  return native.label.startsWith("region-") ? <RegionWindow /> : <PinWindow />;
}
