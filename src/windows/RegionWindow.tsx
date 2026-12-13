import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { message } from "@tauri-apps/plugin-dialog";
import { errorText } from "../app/context";
import { useI18n, useWindowTitle } from "../lib/i18n";
import { moveRegion, pixelPoint, regionBox, sizePosition, type Extent, type Point, type Region } from "../lib/region";

type Frame = Extent & { id: number; text: boolean };
type Action = "capture" | "pin" | "markup" | "text";
type Drag = { last: Point; moving: boolean; hold: boolean };

export function RegionWindow() {
  const { t } = useI18n();
  useWindowTitle(t("区域截图"));
  const [frame, setFrame] = useState<Frame | null>(null);
  const latest = useRef(0);
  const clear = useCallback((id: number) => {
    latest.current = Math.max(latest.current, id);
    setFrame((current) => current?.id === id ? null : current);
  }, []);

  useEffect(() => {
    let active = true;
    const receive = (next: Frame | null) => {
      if (active && next && next.id > latest.current) {
        latest.current = next.id;
        setFrame(next);
      }
    };
    const ready = listen<Frame>("region-ready", ({ payload }) => receive(payload));
    const cleared = listen<number>("region-cleared", ({ payload }) => { if (active) clear(payload); });
    void Promise.all([ready, cleared]).then(async () => {
      if (active) receive(await invoke<Frame | null>("current_region"));
    }).catch((error) => console.error("Region picker initialization failed", error));
    return () => {
      active = false;
      for (const sub of [ready, cleared]) void sub.then((off) => off());
    };
  }, [clear]);

  return frame && <Picker key={frame.id} frame={frame} clear={clear} />;
}

function readViewport(surface: HTMLElement | null, fallback: Extent): Extent {
  const rect = surface?.getBoundingClientRect();
  if (rect && rect.width > 0 && rect.height > 0) {
    return { width: rect.width, height: rect.height };
  }
  return innerWidth > 0 && innerHeight > 0 ? { width: innerWidth, height: innerHeight } : fallback;
}

function Picker({ frame, clear }: { frame: Frame; clear: (id: number) => void }) {
  const { t } = useI18n();
  const { id, width, height } = frame;
  const canvas = useRef<HTMLCanvasElement>(null);
  const ready = useRef(false);
  const busy = useRef(false);
  const space = useRef(false);
  const drag = useRef<Drag | null>(null);
  const [viewport, setViewport] = useState<Extent>(() => readViewport(null, frame));
  const [selection, select] = useState<Region | null>(null);
  const [adjusting, adjust] = useState(false);
  const scale = { x: width / viewport.width, y: height / viewport.height };
  const box = selection && regionBox(selection, scale);

  const syncViewport = useCallback(() => {
    setViewport((prev) => {
      const next = readViewport(canvas.current, prev);
      return next.width === prev.width && next.height === prev.height ? prev : next;
    });
  }, []);

  const cancel = useCallback(() => {
    if (busy.current) return;
    busy.current = true;
    void invoke("cancel_region", { id }).catch(() => {}).finally(() => clear(id));
  }, [id, clear]);

  const loadFailed = useEffectEvent(() => {
    cancel();
    void message(t("无法显示选区，请重新截图"), { kind: "error" });
  });
  useEffect(() => {
    const node = canvas.current!;
    const abort = new AbortController();
    async function load() {
      const response = await fetch(convertFileSrc("region/" + id, "media"), { signal: abort.signal });
      if (!response.ok) throw new Error();
      const bytes = await response.arrayBuffer();
      if (abort.signal.aborted) return;
      const context = node.getContext("2d", { alpha: false });
      if (!context) throw new Error();
      node.width = width;
      node.height = height;
      context.putImageData(new ImageData(new Uint8ClampedArray(bytes), width, height), 0, 0);
      await invoke("show_overlay", { id });
      if (!abort.signal.aborted) syncViewport();
      ready.current = !abort.signal.aborted;
    }
    queueMicrotask(() => {
      if (!abort.signal.aborted) void load().catch(() => { if (!abort.signal.aborted) loadFailed(); });
    });
    return () => {
      abort.abort();
      ready.current = false;
      node.width = node.height = 0;
    };
  }, [id, width, height, syncViewport]);

  function commit({ start, end }: Region, action: Action = "capture") {
    if (busy.current || !ready.current) return;
    if (start.x === end.x || start.y === end.y) {
      select(null);
      adjust(false);
      return;
    }
    busy.current = true;
    const coords = [start.x / width, start.y / height, end.x / width, end.y / height];
    void invoke("finish_region", { id, coords, action })
      .catch(async (error) => {
        clear(id);
        await message(errorText(error), { kind: "error" });
      })
      .finally(() => clear(id));
  }

  const keyboard = useEffectEvent((event: KeyboardEvent) => {
    if (busy.current || !ready.current || event.isComposing || event.metaKey || event.ctrlKey) return;
    if (event.key === "Escape") return cancel();
    if (!selection) return;
    if (event.key === " ") {
      event.preventDefault();
      space.current = true;
      return;
    }
    if (event.key.startsWith("Arrow")) {
      event.preventDefault();
      const corner = event.altKey ? "start" : "end";
      const step = event.shiftKey ? 10 : 1;
      const dx = Number(event.key === "ArrowRight") - Number(event.key === "ArrowLeft");
      const dy = Number(event.key === "ArrowDown") - Number(event.key === "ArrowUp");
      const point = pixelPoint({ x: selection[corner].x + dx * step, y: selection[corner].y + dy * step }, frame);
      select({ ...selection, [corner]: point });
      if (drag.current) drag.current.hold = true;
      adjust(true);
      return;
    }
    if (event.altKey || event.repeat) return;
    switch (event.key.toLowerCase()) {
      case "enter": commit(selection); break;
      case "p": commit(selection, "pin"); break;
      case "m": commit(selection, "markup"); break;
      case "t": if (frame.text) commit(selection, "text"); break;
    }
  });
  useEffect(() => {
    const keyUp = (event: KeyboardEvent) => { if (event.key === " ") space.current = false; };
    const blur = () => { if (ready.current) cancel(); };
    window.addEventListener("keydown", keyboard);
    window.addEventListener("keyup", keyUp);
    window.addEventListener("blur", blur);
    window.addEventListener("resize", syncViewport);
    return () => {
      window.removeEventListener("keydown", keyboard);
      window.removeEventListener("keyup", keyUp);
      window.removeEventListener("blur", blur);
      window.removeEventListener("resize", syncViewport);
    };
  }, [cancel, syncViewport]);

  const position = (event: React.PointerEvent) => {
    const rect = event.currentTarget.getBoundingClientRect();
    const view = rect.width > 0 && rect.height > 0 ? rect : readViewport(canvas.current, viewport);
    const originX = rect.width > 0 ? rect.left : 0;
    const originY = rect.height > 0 ? rect.top : 0;
    return pixelPoint(
      { x: ((event.clientX - originX) * width) / view.width, y: ((event.clientY - originY) * height) / view.height },
      frame,
    );
  };
  function update(event: React.PointerEvent, current: Drag, region: Region) {
    const point = position(event);
    const delta = { x: point.x - current.last.x, y: point.y - current.last.y };
    current.last = point;
    if (current.moving || space.current) return moveRegion(region, delta, frame);
    if (!delta.x && !delta.y) return region;
    return { start: region.start, end: point };
  }

  const guideAtTop = box && box.top > viewport.height - box.top - box.height;
  const room = !box || (guideAtTop ? box.top : viewport.height - box.top - box.height) > 126;
  return (
    <main className="region-view"
      onContextMenu={(event) => { event.preventDefault(); cancel(); }}
      onPointerDown={(event) => {
        if (event.button !== 0 || busy.current || !ready.current || drag.current) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        syncViewport();
        const point = position(event);
        const handle = (event.target as HTMLElement).dataset.corner;
        const moving = adjusting && (event.target as HTMLElement).classList.contains("region-outline");
        drag.current = { last: point, moving, hold: moving || !!handle };
        if (moving) return;
        if (handle && selection) {
          const xs = [selection.start.x, selection.end.x].sort((a, b) => a - b);
          const ys = [selection.start.y, selection.end.y].sort((a, b) => a - b);
          const x = Number(handle.includes("e")), y = Number(handle.includes("s"));
          select({ start: { x: xs[1 - x], y: ys[1 - y] }, end: { x: xs[x], y: ys[y] } });
        } else {
          select({ start: point, end: point });
          adjust(false);
        }
      }}
      onPointerMove={(event) => {
        if (drag.current && selection) select(update(event, drag.current, selection));
      }}
      onPointerCancel={() => { drag.current = null; select(null); adjust(false); }}
      onPointerUp={(event) => {
        const current = drag.current;
        if (event.button !== 0 || !selection || !current) return;
        drag.current = null;
        const next = update(event, current, selection);
        if (event.shiftKey || current.hold) {
          select(next);
          adjust(true);
        } else commit(next);
      }}
    >
      <canvas ref={canvas} />
      {box && selection ? (
        <>
          <div className={adjusting ? "region-outline is-adjusting" : "region-outline"} style={box}>
            {adjusting && ["nw", "ne", "sw", "se"].map((corner) => <i key={corner} data-corner={corner} />)}
          </div>
          <div className="region-size" style={sizePosition(box, viewport)}>
            {Math.abs(selection.end.x - selection.start.x)} × {Math.abs(selection.end.y - selection.start.y)}
          </div>
        </>
      ) : <div className="region-dim" />}
      {room && (
        <div className="region-guide" style={guideAtTop ? { top: 32, bottom: "auto" } : undefined}>
          {!box ? t("拖动截图 · 按住 Shift 松手微调 · Esc 取消") : (
            <>
              <div>{adjusting ? t("方向键微调 · Shift 快调 · Alt 调起点 · Enter 截图") : t("按住空格平移 · Shift 松手微调")}</div>
              <div>{t("P 贴图 · M 标注")}{frame.text && t(" · T 提取文字")} · {t("Esc 取消")}</div>
            </>
          )}
        </div>
      )}
    </main>
  );
}
