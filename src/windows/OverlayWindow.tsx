import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { currentMonitor, getCurrentWindow, PhysicalSize, LogicalPosition } from "@tauri-apps/api/window";
import { Lock, LockOpen, X } from "lucide-react";
import type { Menu } from "@tauri-apps/api/menu";
import { message } from "@tauri-apps/plugin-dialog";
import { errorText } from "../app/context";
import { annotateSnapshot, copyImageText, copySnapshot, onOverlaysChanged, platformCapabilities, setPinLocked } from "../lib/backend";
import { snapshotUrl } from "../lib/media";
import { useI18n, useWindowTitle } from "../lib/i18n";
import { pinLayout, type PinSize } from "../lib/pinLayout";
import { RegionWindow } from "./RegionWindow";
import "./overlay.css";

const native = getCurrentWindow();
const snapshotId = native.label.slice(4);
const report = (error: unknown) => message(errorText(error), { kind: "error" });

async function pinSpace(): Promise<PinSize | null> {
  // WKWebView 的 screenX/Y 不一定对应原生浮窗的位置。
  const [monitor, origin] = await Promise.all([currentMonitor(), native.outerPosition()]);
  if (!monitor) return null;
  const { position, size } = monitor.workArea;
  return {
    width: (position.x + size.width - origin.x) / monitor.scaleFactor,
    height: (position.y + size.height - origin.y) / monitor.scaleFactor,
  };
}

function PinWindow() {
  const { t } = useI18n();
  useWindowTitle(t("桌面贴图"));
  const [locked, setLocked] = useState(false);
  const [opacity, setOpacity] = useState(1);
  const [frame, setFrame] = useState<PinSize | null>(null);
  const [space, setSpace] = useState<PinSize | null>(null);
  const toolRequest = useRef(0);
  const ratio = useRef(0);
  const zoom = useRef<{ edge: number; initialLogical: number; dpr: number } | null>(null);
  const pending = useRef(0);
  const image = useRef<HTMLImageElement>(null);
  const drag = useRef<{ x: number; y: number } | null>(null);
  const menu = useRef<Promise<Menu> | null>(null);

  // 按钮在图片外侧。仅在使用时扩展原生窗口，离开后不留挡住桌面点击的透明区。
  async function revealTools() {
    if (locked || space) return;
    const request = ++toolRequest.current;
    const available = await pinSpace().catch(() => null);
    if (request !== toolRequest.current) return;
    setFrame((size) => size ?? { width: innerWidth, height: innerHeight });
    setSpace(available ?? { width: Infinity, height: Infinity });
  }

  function hideTools() {
    toolRequest.current++;
    setSpace(null);
  }

  const tools = frame && space ? pinLayout(frame, space) : null;
  const width = tools?.width ?? frame?.width;
  const height = tools?.height ?? frame?.height;
  useLayoutEffect(() => {
    if (!width || !height) return;
    const dpr = devicePixelRatio || 1;
    let current = true;
    void native.setSize(new PhysicalSize(Math.round(width * dpr), Math.round(height * dpr))).catch((error) => {
      if (!current) return;
      hideTools();
      setFrame(null);
      zoom.current = null;
      void report(error);
    });
    return () => { current = false; };
  }, [frame, width, height]);

  function actualSize() {
    const element = image.current;
    if (!element?.naturalWidth || !element.naturalHeight) return;
    cancelAnimationFrame(pending.current);
    const { naturalWidth: width, naturalHeight: height } = element;
    const dpr = devicePixelRatio || 1;
    zoom.current = {
      dpr, edge: Math.max(width, height),
      initialLogical: zoom.current?.initialLogical ?? Math.max(element.clientWidth || innerWidth, element.clientHeight || innerHeight),
    };
    setFrame({ width: width / dpr, height: height / dpr });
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
        hideTools();
      }
      setLocked(isLocked);
    });
    return () => {
      toolRequest.current++;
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
      style={frame ?? undefined}
      data-tools={tools?.side}
      aria-keyshortcuts="L Escape Shift+F10"
      onMouseEnter={revealTools}
      onMouseLeave={(event) => {
        if (!event.currentTarget.matches(":focus-within")) hideTools();
      }}
      onFocus={revealTools}
      onBlur={(event) => {
        if (event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget)) return;
        if (!event.currentTarget.matches(":hover")) hideTools();
      }}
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
          const initialLogical = wide ? frame?.width ?? innerWidth : frame?.height ?? innerHeight;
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
          setFrame({ width: (wide ? long : short) / dpr, height: (wide ? short : long) / dpr });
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
      {!locked && (!space || tools) && (
        <div className="pin-rail" style={tools?.rail}>
          <div className="pin-controls">
            <button
              type="button"
              onClick={() => void setPinLocked(true).catch(report)}
              aria-label={t("锁定贴图")}
              title={t("锁定后鼠标穿透，移到贴图右上角可解锁")}
              aria-keyshortcuts="L"
            >
              <Lock aria-hidden="true" />
            </button>
            <button type="button" onClick={() => void native.close()} aria-label={t("关闭")} title={t("关闭")} aria-keyshortcuts="Escape">
              <X aria-hidden="true" />
            </button>
          </div>
        </div>
      )}
    </main>
  );
}

function UnlockPinButton() {
  const { t } = useI18n();
  const label = t("解锁这张贴图");
  useWindowTitle(label);
  return (
    <button
      type="button"
      className="pin-unlock"
      aria-label={label}
      title={label}
      onClick={() => void setPinLocked(false).catch(report)}
    >
      <LockOpen size={16} aria-hidden="true" />
    </button>
  );
}

export default function OverlayWindow() {
  if (native.label === "unlock-pin") return <UnlockPinButton />;
  return native.label.startsWith("region-") ? <RegionWindow /> : <PinWindow />;
}
