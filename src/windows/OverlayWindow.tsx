import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow, PhysicalSize, LogicalPosition } from "@tauri-apps/api/window";
import { Unlock, X } from "lucide-react";
import type { Menu } from "@tauri-apps/api/menu";
import { message } from "@tauri-apps/plugin-dialog";
import { errorText } from "../app/context";
import { annotateSnapshot, copyImageText, copySnapshot, onOverlaysChanged, platformCapabilities, setPinLocked } from "../lib/backend";
import { snapshotUrl } from "../lib/media";
import { useI18n, useWindowTitle } from "../lib/i18n";
import { RegionWindow } from "./RegionWindow";
import "./overlay.css";

const native = getCurrentWindow();
const snapshotId = native.label.slice(4);
const report = (error: unknown) => message(errorText(error), { kind: "error" });

function PinWindow() {
  const { t } = useI18n();
  useWindowTitle(t("桌面贴图"));
  const [locked, setLocked] = useState(false);
  const [opacity, setOpacity] = useState(1);
  const ratio = useRef(0);
  const zoom = useRef<{ edge: number; initialLogical: number; dpr: number } | null>(null);
  const pending = useRef(0);
  const image = useRef<HTMLImageElement>(null);
  const drag = useRef<{ x: number; y: number } | null>(null);
  const menu = useRef<Promise<Menu> | null>(null);

  function actualSize() {
    const element = image.current;
    if (!element?.naturalWidth || !element.naturalHeight) return;
    cancelAnimationFrame(pending.current);
    const { naturalWidth: width, naturalHeight: height } = element;
    const dpr = devicePixelRatio || 1;
    zoom.current = {
      dpr, edge: Math.max(width, height),
      initialLogical: zoom.current?.initialLogical ?? Math.max(innerWidth, innerHeight),
    };
    void native.setSize(new PhysicalSize(width, height)).catch(report);
  }

  // A system menu can extend beyond the bounds of a very narrow pin. Reuse the native callbacks.
  async function createMenu() {
    const [{ Menu }, caps] = await Promise.all([
      import("@tauri-apps/api/menu"), platformCapabilities().catch(() => null),
    ]);
    return Menu.new({ items: [
      { text: t("复制图片"), action: () => void copySnapshot(snapshotId).catch(report) },
      { text: t("提取并复制文字"), enabled: !!caps?.textRecognition?.available, action: () => void copyImageText(snapshotId).catch(report) },
      { text: t("标注"), action: () => void annotateSnapshot(snapshotId).catch(report) },
      { item: "Separator" },
      { text: t("原始像素大小"), action: actualSize },
      { text: t("锁定贴图"), action: () => void setPinLocked(true).catch(report) },
      { text: t("关闭"), action: () => void native.close() },
    ] });
  }

  async function popup(at?: LogicalPosition) {
    try {
      menu.current ??= createMenu();
      await (await menu.current).popup(at);
    } catch (error) {
      menu.current = null;
      await report(error);
    }
  }

  useEffect(() => {
    const listener = onOverlaysChanged((status) => {
      const isLocked = status.locked.includes(native.label);
      if (isLocked) {
        drag.current = null;
        cancelAnimationFrame(pending.current);
      }
      setLocked(isLocked);
    });
    return () => {
      void listener.then((off) => off());
      if (menu.current) void menu.current.then((value) => value.close()).catch(() => {});
      cancelAnimationFrame(pending.current);
    };
  }, []);
  useEffect(() => {
    const keyboard = (e: KeyboardEvent) => {
      if (e.repeat || e.metaKey || e.ctrlKey || e.altKey || e.isComposing) return;
      if (e.key === "Escape") void native.close();
      if (e.key.toLowerCase() === "l") void setPinLocked(!locked).catch(report);
      if (locked) return;
      if (e.key === "1" || e.key === "0") actualSize();
      if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
        e.preventDefault();
        void popup();
      }
    };
    window.addEventListener("keydown", keyboard);
    return () => window.removeEventListener("keydown", keyboard);
  }, [locked]);
  return (
    <main
      className={locked ? "pin-view is-locked" : "pin-view"}
      onContextMenu={(event) => {
        event.preventDefault();
        if (!locked) void popup(new LogicalPosition(event.clientX, event.clientY));
      }}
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
        const minimum = Math.min(72, initialLogical * dpr, edge);
        const requested = edge * Math.exp(-event.deltaY * 0.002);
        const next = Math.max(minimum, Math.min(Math.max(4096, edge), requested));
        if (next === edge) return;
        zoom.current.edge = next;
        cancelAnimationFrame(pending.current);
        pending.current = requestAnimationFrame(() => {
          const long = Math.max(1, Math.round(next));
          const short = Math.max(1, Math.round(wide ? next / r : next * r));
          void native.setSize(wide ? new PhysicalSize(long, short) : new PhysicalSize(short, long)).catch(report);
        });
      }}
    >
      <img
        ref={image}
        src={snapshotUrl(snapshotId)}
        alt={t("桌面贴图")}
        style={{ opacity: locked ? Math.min(opacity, 0.55) : opacity }}
        draggable={false}
        onMouseDown={(event) => {
          if (!locked && event.button === 0) drag.current = { x: event.clientX, y: event.clientY };
        }}
        onMouseUp={() => { drag.current = null; }}
        onDoubleClick={() => { if (!locked) actualSize(); }}
        onMouseMove={(event) => {
          if (!drag.current || locked || !(event.buttons & 1)) return;
          if (Math.hypot(event.clientX - drag.current.x, event.clientY - drag.current.y) < 3) return;
          drag.current = null;
          void native.startDragging().catch(report);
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
      {!locked && <div className="pin-controls">
        <button
          type="button"
          onClick={() => void setPinLocked(true).catch(report)}
          aria-label={t("锁定贴图")}
          title={t("锁定后鼠标穿透，可从桌宠或托盘解锁")}
          aria-keyshortcuts="L"
        >
          <Unlock />
        </button>
        <button type="button" onClick={() => void native.close()} aria-label={t("关闭")}>
          <X />
        </button>
      </div>}
    </main>
  );
}

export default function OverlayWindow() {
  return native.label.startsWith("region-") ? <RegionWindow /> : <PinWindow />;
}
