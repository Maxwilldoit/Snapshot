import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow, PhysicalSize } from "@tauri-apps/api/window";
import { Lock, Unlock, X } from "lucide-react";
import { snapshotUrl } from "../lib/media";
import { useI18n, useWindowTitle } from "../lib/i18n";
import { RegionWindow } from "./RegionWindow";
import "./overlay.css";

const native = getCurrentWindow();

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
