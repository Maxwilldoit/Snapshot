import "../styles.css";
import "../styles/surface.css";
import "../styles/annotate.css";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { Choices } from "../components/ui/Choices";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { markupUrl } from "../lib/media";
import { Check, Copy, Crop, Highlighter, MousePointer2, PenLine, Redo2, Undo2 } from "lucide-react";
import { localizeMessage, useI18n, useWindowTitle } from "../lib/i18n";
import {
  COLORS,
  DEFAULT_HIGHLIGHT_COLOR,
  DEFAULT_PEN_COLOR,
  SIZE_DEFAULT,
  SIZE_MAX,
  SIZE_MIN,
  clampSize,
  commitCrop,
  cropBounds,
  handleAt,
  isTooSmall,
  moveShape,
  resizeShape,
  squareFrom,
  strokeWidth,
  topHit,
  type BrushTool,
  type Handle,
  type Point,
  type Rect,
  type Shape,
  type Size,
  type Tool,
  type Viewport,
} from "../lib/annotate/model";
import { renderScene } from "../lib/annotate/render";

/** 有标注时第一次按 Esc 只提示，这么久内再按一次才放弃并关闭 */
const ESC_CONFIRM_MS = 2000;
const HISTORY_LIMIT = 100;
/** 动效时长（毫秒）：都很短，只为看清发生了什么，不让人等 */
const MOTION = { appear: 140, fade: 120, handles: 120, toast: 140 };
/** 保存成功后，按钮打勾 + 提示停留这么久再收起窗口 */
const DONE_MS = 450;
/** 点中对象的容差、把手的抓取半径（屏幕像素） */
const HIT_SLOP = 8;
const HANDLE_REACH = 11;
/** 拖拽小于这么多屏幕像素算误点，不留下对象 */
const MIN_DRAG = 4;

const reducedMotion = () => typeof window !== "undefined" && !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
const easeOut = (value: number) => 1 - Math.pow(1 - value, 3);

const isMac = typeof navigator !== "undefined" && /Macintosh|Mac OS X/.test(navigator.userAgent);
const mod = isMac ? "⌘" : "Ctrl+";
const shift = isMac ? "⇧" : "Shift+";

type Drag =
  /** `pick`：按下的地方压着一个对象；这一下若只是点（没拖出形状），就改为选中它 */
  | { kind: "draw"; id: number; before: Shape[]; anchor: Point; pick: number | null }
  | { kind: "move"; id: number; before: Shape[]; start: Point; origin: Shape; moved: boolean }
  | { kind: "resize"; id: number; before: Shape[]; handle: Handle; origin: Shape; moved: boolean };
/** 标注始终用原图坐标；裁剪只收紧取景框，所以裁完还能接着裁、撤销一步退回上一个取景框 */
type EditState = { shapes: Shape[]; view: Viewport };
type AnnotationSession = { id: number; title: string; imageData?: string };
type Toast = { text: string; key: number; leaving: boolean };
type BrushStyle = { color: string; size: Size };

/** 工具栏从左到右的顺序：数字键 1–5 按这个顺序，字母键是同一组工具的助记别名 */
const TOOL_ORDER: Tool[] = ["select", "pen", "highlight", "mosaic", "crop"];
const TOOL_LETTERS: Record<string, Tool> = { v: "select", p: "pen", h: "highlight", m: "mosaic", c: "crop" };
const letterOf = (tool: Tool) => Object.keys(TOOL_LETTERS).find((letter) => TOOL_LETTERS[letter] === tool)!.toUpperCase();
/** 按物理键位认数字（数字行和小键盘都行），AZERTY 之类不按 ⇧ 也出数字的键盘照样能用 */
const toolForKey = (event: KeyboardEvent): Tool | undefined => {
  const digit = /^(?:Digit|Numpad)([1-5])$/.exec(event.code ?? "")?.[1] ?? (/^[1-5]$/.test(event.key) ? event.key : undefined);
  if (digit) return TOOL_ORDER[Number(digit) - 1];
  return TOOL_LETTERS[event.key.toLowerCase()];
};

/** 画笔与荧光笔各自独立记忆颜色和粗细（画笔默认黑色，荧光笔默认黄色） */
const STYLE_STORAGE: Record<BrushTool, string> = {
  pen: "snapshot.annotate.pen",
  highlight: "snapshot.annotate.highlight",
};
const DEFAULT_STYLE: Record<BrushTool, BrushStyle> = {
  pen: { color: DEFAULT_PEN_COLOR, size: SIZE_DEFAULT },
  highlight: { color: DEFAULT_HIGHLIGHT_COLOR, size: SIZE_DEFAULT },
};
function loadBrushStyle(brush: BrushTool): BrushStyle {
  const fallback = DEFAULT_STYLE[brush];
  try {
    const raw = window.localStorage?.getItem(STYLE_STORAGE[brush]);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw) as Partial<BrushStyle>;
    const color = typeof parsed.color === "string" && (COLORS as readonly string[]).includes(parsed.color)
      ? parsed.color
      : fallback.color;
    return { color, size: clampSize(Number(parsed.size)) };
  } catch {
    return fallback;
  }
}
function storeBrushStyle(brush: BrushTool, style: BrushStyle) {
  try {
    window.localStorage?.setItem(STYLE_STORAGE[brush], JSON.stringify(style));
  } catch {
    // 存不了就只在这次窗口里生效
  }
}

const MOSAIC_SIZE_STORAGE = "snapshot.annotate.mosaic";
function loadMosaicSize(): Size {
  try {
    const raw = window.localStorage?.getItem(MOSAIC_SIZE_STORAGE);
    if (!raw) return SIZE_DEFAULT;
    return clampSize(Number(JSON.parse(raw)));
  } catch {
    return SIZE_DEFAULT;
  }
}
function storeMosaicSize(size: Size) {
  try {
    window.localStorage?.setItem(MOSAIC_SIZE_STORAGE, JSON.stringify(size));
  } catch {
    // 存不了就只在这次窗口里生效
  }
}

/** 马赛克图标：4×4 深浅交错像素格，一眼看出是打码本身 */
function MosaicIcon() {
  return (
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <defs>
        <clipPath id="an-mosaic-clip">
          <rect x="2" y="2" width="12" height="12" rx="2" />
        </clipPath>
      </defs>
      <g clipPath="url(#an-mosaic-clip)">
        {[0, 1, 2, 3].flatMap((row) =>
          [0, 1, 2, 3].map((col) => (
            <rect
              key={`${row}-${col}`}
              x={2 + col * 3}
              y={2 + row * 3}
              width="3"
              height="3"
              fill="currentColor"
              fillOpacity={(row + col) % 2 === 0 ? 1 : 0.28}
            />
          )),
        )}
      </g>
    </svg>
  );
}

/**
 * 截后标注：选择、画笔、荧光笔、马赛克、裁剪。
 * - 画笔（默认黑色）与荧光笔（默认黄色）各自独立记忆颜色与粗细，点击工具唤起悬浮弹层；
 * - 马赛克是独立工具（M / 4），直接拉框打码，不与笔刷颜色混杂；
 * - 遵循「拖 = 画，点 = 选」：按下拖出新的一笔/马赛克块，只点一下则选中下面的标注。
 */
export function AnnotateWindow() {
  const { t } = useI18n();
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const stageRef = useRef<HTMLDivElement | null>(null);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const stylePopRef = useRef<HTMLDivElement | null>(null);
  const original = useRef<HTMLImageElement | null>(null);
  const ratioRef = useRef(1);
  const loadVersion = useRef(0);
  const nextId = useRef(1);
  const drag = useRef<Drag | null>(null);
  const view = useRef<Viewport | null>(null);
  const cropDrag = useRef<{ anchor: Point; bounds: Rect } | null>(null);
  const sessionId = useRef<number | null>(null);
  const loadingSession = useRef(false);
  const busyRef = useRef(false);
  const doneTimer = useRef(0);
  const queuedRequest = useRef<{ next: string | null } | null>(null);
  const past = useRef<EditState[]>([]);
  const future = useRef<EditState[]>([]);
  const escArmedAt = useRef(0);
  const toolsRef = useRef<HTMLDivElement | null>(null);
  // 只在屏幕上的动效状态：放在 ref 里，由逐帧绘制读取，不触发 React 重渲染
  const hoverRef = useRef<number | null>(null);
  const appearRef = useRef(new Map<number, { start: number }>());
  const ghostsRef = useRef<Array<{ shape: Shape; index: number; start: number }>>([]);
  const selectionAnim = useRef<{ id: number; start: number } | null>(null);
  const frameRef = useRef(0);
  const toastTimer = useRef(0);
  const toastKey = useRef(0);

  const [shapes, setShapesState] = useState<Shape[]>([]);
  const redacted = shapes.some((shape) => shape.type === "mosaic");
  const shapesRef = useRef<Shape[]>([]);
  const [selectedId, setSelectedState] = useState<number | null>(null);
  const selectedRef = useRef<number | null>(null);
  const [historyTick, setHistoryTick] = useState(0);
  const [ready, setReady] = useState(false);
  const [natural, setNatural] = useState<{ width: number; height: number } | null>(null);
  const [display, setDisplay] = useState<{ width: number; height: number } | null>(null);
  const [tool, setTool] = useState<Tool>("pen");
  const [brushStyles, setBrushStyles] = useState<Record<BrushTool, BrushStyle>>(() => ({
    pen: loadBrushStyle("pen"),
    highlight: loadBrushStyle("highlight"),
  }));
  const [mosaicSize, setMosaicSize] = useState<Size>(loadMosaicSize);
  const [solid, setSolid] = useState(false);
  /** 拖粗细滑杆时实时改选中的对象，松手才记一步撤销 */
  const sizeBefore = useRef<Shape[] | null>(null);
  /** 样式弹层：画笔/荧光笔调颜色和粗细，打码可切换马赛克和实色遮盖，悬浮在工具下方 */
  const [styleOpen, setStyleOpen] = useState(false);
  const [styleX, setStyleX] = useState<number | null>(null);
  const [done, setDone] = useState(false);
  const [title, setTitle] = useState("");
  useWindowTitle(title ? t("标注 · {app}", { app: title }) : t("标注截图"));
  const [toast, setToast] = useState<Toast | null>(null);
  const [busy, setBusy] = useState(false);

  /** 底部提示条：`hideAfter` 毫秒后淡出；不传就一直显示（读取中、没有截图） */
  const setStatus = useCallback((text: string, hideAfter?: number) => {
    window.clearTimeout(toastTimer.current);
    if (!text) {
      setToast((current) => (current ? { ...current, leaving: true } : null));
      toastTimer.current = window.setTimeout(() => setToast(null), reducedMotion() ? 0 : MOTION.toast);
      return;
    }
    setToast((current) => (current && current.text === text && !current.leaving ? current : { text, key: ++toastKey.current, leaving: false }));
    if (hideAfter) toastTimer.current = window.setTimeout(() => setStatus(""), hideAfter);
  }, []);
  useEffect(() => () => window.clearTimeout(toastTimer.current), []);

  const setShapes = (next: Shape[]) => {
    shapesRef.current = next;
    setShapesState(next);
  };
  const select = (id: number | null) => {
    if (id != null && id !== selectedRef.current) selectionAnim.current = { id, start: performance.now() };
    selectedRef.current = id;
    setSelectedState(id);
  };
  /** 被删掉的淡出，被恢复的淡入：只做视觉，状态立即生效，连按撤销也不会被拖慢 */
  const animateDiff = (before: Shape[], after: Shape[]) => {
    if (reducedMotion()) return;
    const now = performance.now();
    const kept = new Set(after.map((shape) => shape.id));
    const had = new Set(before.map((shape) => shape.id));
    before.forEach((shape, index) => {
      if (!kept.has(shape.id)) ghostsRef.current.push({ shape, index, start: now });
    });
    ghostsRef.current = ghostsRef.current.slice(-40);
    for (const shape of after) if (!had.has(shape.id)) appearRef.current.set(shape.id, { start: now });
  };

  /** 一步可撤销的编辑：记下编辑前的样子，新的编辑让重做失效 */
  const commit = (before: Shape[], next: Shape[], nextView = view.current) => {
    past.current = [...past.current, { shapes: before, view: view.current! }].slice(-HISTORY_LIMIT);
    future.current = [];
    view.current = nextView;
    if (nextView && canvasRef.current) {
      canvasRef.current.width = nextView.width;
      canvasRef.current.height = nextView.height;
      setNatural({ width: nextView.width, height: nextView.height });
    }
    setShapes(next);
    setHistoryTick((value) => value + 1);
    schedule();
  };

  const loadImage = useCallback(async (loadedMessage?: string) => {
    const version = ++loadVersion.current;
    window.clearTimeout(doneTimer.current);
    doneTimer.current = 0;
    setReady(false);
    setNatural(null);
    setDecision(null);
    setStatus(t("正在读取截图…"));
    drag.current = null;
    cropDrag.current = null;
    view.current = null;
    sessionId.current = null;
    loadingSession.current = true;
    const takeQueuedRequest = (): { next: string | null } | null => {
      const pending = queuedRequest.current;
      queuedRequest.current = null;
      return pending;
    };
    original.current = null;
    past.current = [];
    future.current = [];
    escArmedAt.current = 0;
    shapesRef.current = [];
    setShapesState([]);
    selectedRef.current = null;
    setSelectedState(null);
    setStyleOpen(false);
    setDone(false);
    busyRef.current = false;
    setBusy(false);
    hoverRef.current = null;
    appearRef.current.clear();
    ghostsRef.current = [];
    setHistoryTick((value) => value + 1);
    try {
      const session = await invoke<AnnotationSession | null>("get_annotate_session");
      if (version !== loadVersion.current) return;
      loadingSession.current = false;
      setTitle(session?.title ?? "");
      if (!session) {
        const canvas = canvasRef.current;
        canvas?.getContext("2d")?.clearRect(0, 0, canvas.width, canvas.height);
        setStatus(t("没有待标注的截图"));
        const pendingRequest = takeQueuedRequest();
        if (pendingRequest && !pendingRequest.next) {
          void close();
        }
        return;
      }
      sessionId.current = session.id;
      const pendingRequest = takeQueuedRequest();
      if (pendingRequest) {
        if (pendingRequest.next) {
          void changeImage(pendingRequest.next);
          return;
        }
        void close();
        return;
      }
      const img = new Image();
      // The native media protocol has a different origin. Request CORS before
      // assigning src so mosaic sampling and PNG export can read the canvas.
      img.crossOrigin = "anonymous";
      img.onload = () => {
        if (version !== loadVersion.current) return;
        const canvas = canvasRef.current;
        if (!canvas) return;
        canvas.width = img.naturalWidth;
        canvas.height = img.naturalHeight;
        // 截图是按屏幕像素密度拍的：粗细按逻辑点换算，Retina 上看起来和普通屏一样大
        ratioRef.current = Math.max(1, window.devicePixelRatio || 1);
        original.current = img;
        view.current = { x: 0, y: 0, width: img.naturalWidth, height: img.naturalHeight };
        // 先把首帧画进位图再显示：不然画布会先以空白示人、下一帧才补上图，看起来闪一下
        paintRef.current();
        setNatural({ width: img.naturalWidth, height: img.naturalHeight });
        setReady(true);
        setStatus(loadedMessage ?? "", loadedMessage ? 5000 : 0);
      };
      img.onerror = () => {
        if (version === loadVersion.current) setStatus(t("图片加载失败"));
      };
      img.src = session.imageData ?? markupUrl(session.id);
    } catch (error) {
      if (version === loadVersion.current) {
        loadingSession.current = false;
        setStatus(localizeMessage(error instanceof Error ? error.message : String(error)));
        const pendingRequest = takeQueuedRequest();
        if (pendingRequest && !pendingRequest.next) {
          void close();
        }
      }
    }
  }, [t]);

  useEffect(() => {
    let alive = true;
    let unlisten: (() => void) | undefined;
    void listen("annotate-ready", () => {
      void loadImage();
    }).then((fn) => {
      if (!alive) { fn(); return; }
      unlisten = fn;
      void loadImage();
    });
    return () => {
      alive = false;
      loadVersion.current++;
      window.clearTimeout(doneTimer.current);
      doneTimer.current = 0;
      unlisten?.();
    };
  }, [loadImage]);

  // 截图按逻辑像素 1:1 显示（Retina 上清晰），放不下才等比缩小；窗口由后端按图开好，通常正好装下。
  useLayoutEffect(() => {
    const stage = stageRef.current;
    if (!stage || !natural) {
      setDisplay(null);
      return;
    }
    const fit = () => {
      const style = getComputedStyle(stage);
      const width = stage.clientWidth - parseFloat(style.paddingLeft || "0") - parseFloat(style.paddingRight || "0");
      const height = stage.clientHeight - parseFloat(style.paddingTop || "0") - parseFloat(style.paddingBottom || "0");
      const logicalWidth = natural.width / ratioRef.current;
      const logicalHeight = natural.height / ratioRef.current;
      const scale = width > 0 && height > 0 ? Math.min(1, width / logicalWidth, height / logicalHeight) : 1;
      setDisplay({ width: Math.max(1, Math.floor(logicalWidth * scale)), height: Math.max(1, Math.floor(logicalHeight * scale)) });
    };
    fit();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(fit);
    observer.observe(stage);
    return () => observer.disconnect();
  }, [natural]);

  /** 一个屏幕像素对应多少原图像素 */
  const screenScale = () => {
    const canvas = canvasRef.current;
    if (!canvas) return 1;
    const width = canvas.getBoundingClientRect().width;
    return width > 0 ? canvas.width / width : 1;
  };

  // 逐帧绘制：读 ref 里的最新对象，拖拽时不经过 React，一帧最多画一次；有动效时继续下一帧
  const paint = () => {
    frameRef.current = 0;
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx || !original.current) return;
    const now = performance.now();
    const still = reducedMotion();
    let animating = false;
    const progress = (start: number, duration: number) => {
      if (still) return 1;
      const value = Math.min(1, Math.max(0, (now - start) / duration));
      if (value < 1) animating = true;
      return value;
    };
    const alpha = new Map<number, number>();
    for (const [id, item] of appearRef.current) {
      const value = progress(item.start, MOTION.appear);
      if (value >= 1) {
        appearRef.current.delete(id);
        continue;
      }
      alpha.set(id, easeOut(value));
    }
    const ghosts = ghostsRef.current
      .map((ghost) => ({ ...ghost, value: progress(ghost.start, MOTION.fade) }))
      .filter((ghost) => ghost.value < 1);
    ghostsRef.current = ghosts.map(({ shape, index, start }) => ({ shape, index, start }));
    const selection = selectionAnim.current;
    const selectedId = drag.current?.kind === "draw" ? null : selectedRef.current;
    const selectionProgress = selection && selection.id === selectedId ? easeOut(progress(selection.start, MOTION.handles)) : 1;
    renderScene(ctx, {
      image: original.current,
      width: canvas.width,
      height: canvas.height,
      offsetX: view.current?.x ?? 0,
      offsetY: view.current?.y ?? 0,
      shapes: shapesRef.current,
      ratio: ratioRef.current,
      selectedId,
      pixelsPerScreenPixel: screenScale(),
      hoverId: drag.current ? null : hoverRef.current,
      alpha,
      ghosts: ghosts.map((ghost) => ({ shape: ghost.shape, index: ghost.index, alpha: 1 - easeOut(ghost.value) })),
      selectionProgress,
    });
    const box = cropDrag.current?.bounds;
    if (box) {
      const right = box.x + box.w;
      const bottom = box.y + box.h;
      ctx.save();
      ctx.fillStyle = "rgba(0, 0, 0, 0.56)";
      ctx.fillRect(0, 0, canvas.width, box.y);
      ctx.fillRect(0, bottom, canvas.width, canvas.height - bottom);
      ctx.fillRect(0, box.y, box.x, box.h);
      ctx.fillRect(right, box.y, canvas.width - right, box.h);
      ctx.strokeStyle = "#ffffff";
      ctx.lineWidth = screenScale();
      ctx.strokeRect(box.x, box.y, box.w, box.h);
      ctx.restore();
    }
    if (animating) schedule();
  };
  const paintRef = useRef(paint);
  paintRef.current = paint;
  function schedule() {
    if (frameRef.current) return;
    frameRef.current = requestAnimationFrame(() => paintRef.current());
  }
  useEffect(() => () => cancelAnimationFrame(frameRef.current), []);
  /** 拖拽中的实时更新：只改 ref 并排一帧，松手时再一次性提交给 React */
  const setLive = (next: Shape[]) => {
    shapesRef.current = next;
    schedule();
  };

  // 对象、选中或尺寸变化时重画
  useEffect(() => {
    if (ready) schedule();
  }, [shapes, selectedId, ready, display]);

  function canvasPoint(event: React.PointerEvent<HTMLCanvasElement> | React.MouseEvent<HTMLCanvasElement>) {
    const canvas = canvasRef.current!;
    const rect = canvas.getBoundingClientRect();
    // 拖出画布也照样跟手，但点落在图片边上，不会画到图外面去；返回的是原图坐标（含取景框偏移）
    const offsetX = view.current?.x ?? 0;
    const offsetY = view.current?.y ?? 0;
    return {
      x: offsetX + Math.max(0, Math.min(canvas.width, (event.clientX - rect.left) * (canvas.width / rect.width))),
      y: offsetY + Math.max(0, Math.min(canvas.height, (event.clientY - rect.top) * (canvas.height / rect.height))),
    };
  }

  /** 原图坐标 → 画布（当前取景框）坐标，给裁剪选区用 */
  const toCanvas = (point: Point): Point => ({ x: point.x - (view.current?.x ?? 0), y: point.y - (view.current?.y ?? 0) });

  /** 把手的抓取半径：一般 11px；对象很小时收窄，免得想拖边线移动却抓到了角 */
  const handleReach = (shape: Shape, unit: number) => {
    const size = shape.type === "mosaic" ? Math.min(shape.w, shape.h) : Infinity;
    return Math.min(HANDLE_REACH * unit, Math.max(6 * unit, size * 0.4));
  };
  const shapeById = (id: number | null) => (id == null ? null : shapesRef.current.find((shape) => shape.id === id) ?? null);
  const replace = (list: Shape[], next: Shape) => list.map((shape) => (shape.id === next.id ? next : shape));

  // ---------- 指针 ----------

  function onPointerDown(event: React.PointerEvent<HTMLCanvasElement>) {
    if (!ready || busy || event.button !== 0 || drag.current || cropDrag.current) return;
    setStyleOpen(false);
    endSize();
    escArmedAt.current = 0;
    const point = canvasPoint(event);
    const unit = screenScale();
    const ratio = ratioRef.current;
    const before = shapesRef.current;
    const selected = shapeById(selectedRef.current);
    event.currentTarget.setPointerCapture?.(event.pointerId);

    if (tool === "crop") {
      const canvas = event.currentTarget;
      const local = toCanvas(point);
      cropDrag.current = { anchor: local, bounds: cropBounds(local, local, canvas.width, canvas.height) };
      schedule();
      return;
    }

    // 已经选中的那个：在任何工具下都能直接拖把手、拖本身
    const handle = selected ? handleAt(selected, point, handleReach(selected, unit)) : null;
    if (selected && handle) {
      drag.current = { kind: "resize", id: selected.id, before, handle, origin: selected, moved: false };
      return;
    }
    const hit = topHit(before, point, HIT_SLOP * unit, ratio);
    if (selected && hit?.id === selected.id) {
      drag.current = { kind: "move", id: selected.id, before, start: point, origin: selected, moved: false };
      return;
    }
    if (tool === "select") {
      select(hit?.id ?? null);
      if (hit) drag.current = { kind: "move", id: hit.id, before, start: point, origin: hit, moved: false };
      return;
    }
    select(null);
    const id = nextId.current++;
    const shape: Shape =
      tool === "mosaic"
        ? { id, type: "mosaic", solid: showSolid, size: mosaicSize, x: point.x, y: point.y, w: 0, h: 0 }
        : { id, type: tool, ...brushStyles[tool], points: [point] };
    hoverRef.current = null;
    drag.current = { kind: "draw", id, before, anchor: point, pick: hit?.id ?? null };
    setLive([...before, shape]);
  }

  function hoverCursor(point: Point) {
    const canvas = canvasRef.current;
    if (!canvas) return;
    if (tool === "crop") {
      canvas.style.cursor = "crosshair";
      return;
    }
    const unit = screenScale();
    const selected = shapeById(selectedRef.current);
    const handle = selected ? handleAt(selected, point, handleReach(selected, unit)) : null;
    const hit = handle ? null : topHit(shapesRef.current, point, HIT_SLOP * unit, ratioRef.current);
    // 画图工具下按下去是画，不是选：只有「选择」工具才给悬停细框，免得看着像要被拖走
    const onSelected = hit != null && hit.id === selected?.id;
    const hoverId = tool === "select" ? hit?.id ?? null : null;
    if (hoverId !== hoverRef.current) {
      hoverRef.current = hoverId;
      schedule();
    }
    canvas.style.cursor =
      handle === "nw" || handle === "se" ? "nwse-resize"
      : handle === "ne" || handle === "sw" ? "nesw-resize"
      : handle || onSelected ? "move"
      : tool === "select" ? (hit ? "move" : "default")
      : "crosshair";
  }

  function onPointerMove(event: React.PointerEvent<HTMLCanvasElement>) {
    const point = canvasPoint(event);
    if (cropDrag.current) {
      const canvas = event.currentTarget;
      cropDrag.current.bounds = cropBounds(cropDrag.current.anchor, toCanvas(point), canvas.width, canvas.height);
      schedule();
      return;
    }
    const current = drag.current;
    if (!current) {
      if (ready) hoverCursor(point);
      return;
    }
    const shape = shapeById(current.id);
    if (!shape) return;
    if (current.kind === "draw") {
      let next: Shape = shape;
      if (shape.type === "mosaic") {
        const end = event.shiftKey ? squareFrom(current.anchor, point) : point;
        next = {
          ...shape,
          x: Math.min(current.anchor.x, end.x),
          y: Math.min(current.anchor.y, end.y),
          w: Math.abs(end.x - current.anchor.x),
          h: Math.abs(end.y - current.anchor.y),
        };
      } else {
        // 快速划动时一帧里会合并好几个点，全取上，线条不会变成折线
        const native = event.nativeEvent as PointerEvent;
        const extra = typeof native.getCoalescedEvents === "function"
          ? native.getCoalescedEvents().map((item) => canvasPoint(item as unknown as React.PointerEvent<HTMLCanvasElement>))
          : [];
        next = { ...shape, points: [...shape.points, ...(extra.length ? extra : [point])] };
      }
      setLive(replace(shapesRef.current, next));
    } else if (current.kind === "move") {
      const dx = point.x - current.start.x;
      const dy = point.y - current.start.y;
      if (!current.moved && Math.hypot(dx, dy) < 2 * screenScale()) return;
      current.moved = true;
      setLive(replace(shapesRef.current, moveShape(current.origin, dx, dy)));
    } else {
      current.moved = true;
      setLive(replace(shapesRef.current, resizeShape(current.origin, current.handle, point, event.shiftKey)));
    }
  }

  function onPointerUp() {
    const cropSelection = cropDrag.current?.bounds;
    if (cropSelection) {
      cropDrag.current = null;
      const min = Math.max(1, MIN_DRAG * screenScale());
      if (cropSelection.w >= min && cropSelection.h >= min) {
        applyCrop(cropSelection);
      }
      schedule();
      return;
    }
    const current = drag.current;
    drag.current = null;
    if (!current) return;
    if (current.kind === "draw") {
      const shape = shapeById(current.id);
      if (!shape || isTooSmall(shape, MIN_DRAG * screenScale())) {
        // 只点了一下：没画出东西；点在标注上就选中它，点在空白处就什么都不选
        setShapes(current.before);
        select(current.pick);
        schedule();
        return;
      }
      commit(current.before, shapesRef.current);
    } else if (current.moved) {
      commit(current.before, shapesRef.current);
    }
  }

  /** 松手即裁：选区外立刻裁掉，之后还能在剩下的画面里继续裁；撤销退回上一个取景框 */
  function applyCrop(selection: Rect) {
    if (!view.current) return;
    const next = commitCrop(view.current, selection);
    if (next.x === view.current.x && next.y === view.current.y && next.width === view.current.width && next.height === view.current.height) return;
    select(null);
    commit(shapesRef.current, shapesRef.current, next);
  }

  function nudgeCrop(key: string, moveStart: boolean) {
    const canvas = canvasRef.current;
    if (!canvas || cropDrag.current || !view.current) return;
    const box = { x: 0, y: 0, w: canvas.width, h: canvas.height };
    const start = { x: box.x, y: box.y };
    const end = { x: box.x + box.w, y: box.y + box.h };
    const point = moveStart ? start : end;
    point.x += key === "ArrowLeft" ? -1 : key === "ArrowRight" ? 1 : 0;
    point.y += key === "ArrowUp" ? -1 : key === "ArrowDown" ? 1 : 0;
    if (start.x >= end.x || start.y >= end.y) return;
    const next = cropBounds(start, end, canvas.width, canvas.height);
    if (next.x === box.x && next.y === box.y && next.w === box.w && next.h === box.h) return;
    if (next.w === 0 || next.h === 0) return;
    applyCrop(next);
  }

  /** 拖到一半按 Esc：这一笔/这次拖动作废，回到按下前 */
  function cancelDrag() {
    if (cropDrag.current) {
      cropDrag.current = null;
      schedule();
      return true;
    }
    const current = drag.current;
    if (!current) return false;
    drag.current = null;
    setShapes(current.before);
    if (current.kind === "draw") select(null);
    schedule();
    return true;
  }

  function onPointerLeave() {
    if (drag.current || hoverRef.current == null) return;
    hoverRef.current = null;
    schedule();
  }

  // ---------- 编辑命令 ----------

  function undo() {
    endSize();
    if (!ready || busy || drag.current || cropDrag.current || !past.current.length) return;
    const previous = past.current[past.current.length - 1];
    past.current = past.current.slice(0, -1);
    future.current = [...future.current, { shapes: shapesRef.current, view: view.current! }];
    animateDiff(shapesRef.current, previous.shapes);
    restoreView(previous);
    if (!previous.shapes.some((shape) => shape.id === selectedRef.current)) select(null);
    setHistoryTick((value) => value + 1);
    schedule();
  }

  function redo() {
    endSize();
    if (!ready || busy || drag.current || cropDrag.current || !future.current.length) return;
    const next = future.current[future.current.length - 1];
    future.current = future.current.slice(0, -1);
    past.current = [...past.current, { shapes: shapesRef.current, view: view.current! }];
    animateDiff(shapesRef.current, next.shapes);
    restoreView(next);
    if (!next.shapes.some((shape) => shape.id === selectedRef.current)) select(null);
    setHistoryTick((value) => value + 1);
    schedule();
  }

  /** 撤销/重做共用：取景框和画布尺寸一起回到那一步的样子 */
  function restoreView(state: EditState) {
    view.current = state.view;
    const canvas = canvasRef.current;
    if (canvas) {
      canvas.width = state.view.width;
      canvas.height = state.view.height;
    }
    setNatural({ width: state.view.width, height: state.view.height });
    setShapes(state.shapes);
  }

  function removeSelected() {
    const id = selectedRef.current;
    if (id == null || !shapeById(id)) return;
    const next = shapesRef.current.filter((shape) => shape.id !== id);
    animateDiff(shapesRef.current, next);
    commit(shapesRef.current, next);
    select(null);
  }

  function nudge(dx: number, dy: number) {
    const shape = shapeById(selectedRef.current);
    if (!shape) return;
    commit(shapesRef.current, replace(shapesRef.current, moveShape(shape, dx, dy)));
  }

  const activeBrush: BrushTool | null = tool === "pen" || tool === "highlight" ? tool : null;
  const activeSizedTool: "pen" | "highlight" | "mosaic" | null =
    tool === "pen" || tool === "highlight" || tool === "mosaic" ? tool : null;

  /** 颜色只更新当前这支笔（画笔或荧光笔）自己的记忆；若正好选中了同类笔迹，也同步改它 */
  function applyColor(value: string) {
    if (busy || !activeBrush) return;
    setBrushStyles((current) => {
      const updated = { ...current[activeBrush], color: value };
      storeBrushStyle(activeBrush, updated);
      return { ...current, [activeBrush]: updated };
    });
    const shape = shapeById(selectedRef.current);
    if (!shape || shape.type !== activeBrush || shape.color === value) return;
    commit(shapesRef.current, replace(shapesRef.current, { ...shape, color: value }));
  }

  function changeMask(style: "pixel" | "solid") {
    if (busy) return;
    endSize();
    const next = style === "solid";
    setSolid(next);
    const shape = shapeById(selectedRef.current);
    if (shape?.type === "mosaic" && shape.solid !== next) {
      commit(shapesRef.current, replace(shapesRef.current, { ...shape, solid: next }));
    }
  }

  /** 粗细只更新当前工具（画笔/荧光笔/马赛克）各自的独立记忆；拖动滑杆时实时改到同类选中项上，松手才记一步撤销 */
  function applySize(value: number) {
    if (busy || !activeSizedTool) return;
    const next = clampSize(value);
    if (activeSizedTool === "mosaic") {
      setMosaicSize(next);
      storeMosaicSize(next);
    } else {
      setBrushStyles((current) => {
        const updated = { ...current[activeSizedTool], size: next };
        storeBrushStyle(activeSizedTool, updated);
        return { ...current, [activeSizedTool]: updated };
      });
    }
    const shape = shapeById(selectedRef.current);
    if (!shape || shape.type !== activeSizedTool || shape.size === next) return;
    if (!sizeBefore.current) sizeBefore.current = shapesRef.current;
    setShapes(replace(shapesRef.current, { ...shape, size: next }));
  }

  function endSize() {
    const before = sizeBefore.current;
    sizeBefore.current = null;
    if (before && before !== shapesRef.current) commit(before, shapesRef.current);
  }

  function chooseTool(next: Tool, fromClick = false) {
    if (busy || drag.current || cropDrag.current) return;
    endSize();
    setTool(next);
    const hasPop = next === "pen" || next === "highlight" || next === "mosaic";
    if (fromClick && next === tool && hasPop) {
      setStyleOpen((open) => !open);
    } else {
      setStyleOpen(hasPop);
    }
    if (canvasRef.current) {
      canvasRef.current.style.cursor = next === "crop" ? "crosshair" : "";
      if (next === "crop") canvasRef.current.focus({ preventScroll: true });
    }
    // 只有「选择」或与目标工具同类的选中项保留选中，避免不同工具互相串改参数
    if (next !== "select" && shapeById(selectedRef.current)?.type !== next) {
      select(null);
      if (hoverRef.current) {
        hoverRef.current = null;
        schedule();
      }
    }
  }

  const selectedShape = shapes.find((shape) => shape.id === selectedId);
  const showSolid = selectedShape?.type === "mosaic" ? selectedShape.solid : solid;

  // ---------- 导出 ----------

  /** 按原图分辨率重画一遍（不带选中框），所以 Retina 截图导出也是清晰的原尺寸 */
  function dirty() {
    const frame = view.current;
    const image = original.current;
    return shapesRef.current.length > 0 || !!(frame && image && (frame.width !== image.naturalWidth || frame.height !== image.naturalHeight));
  }

  async function exportPng() {
    if (!dirty()) return new Uint8Array();
    const canvas = canvasRef.current;
    const frame = view.current;
    if (!canvas || !ready || !original.current || !frame) throw new Error(t("截图尚未加载完成"));
    const list = shapesRef.current;
    const output = document.createElement("canvas");
    output.width = canvas.width;
    output.height = canvas.height;
    try {
      const ctx = output.getContext("2d");
      if (!ctx) throw new Error(t("截图尚未加载完成"));
      renderScene(ctx, {
        image: original.current,
        width: output.width,
        height: output.height,
        offsetX: frame.x,
        offsetY: frame.y,
        shapes: list,
        ratio: ratioRef.current,
      });
      const blob = await new Promise<Blob>((resolve, reject) => output.toBlob(
        (file) => file ? resolve(file) : reject(new Error(t("无法导出标注图片"))), "image/png",
      ));
      return new Uint8Array(await blob.arrayBuffer());
    } finally {
      output.width = output.height = 0;
    }
  }

  async function finish(action: "save" | "copy" | "both") {
    if (!ready || busy || busyRef.current || drag.current || cropDrag.current || sessionId.current == null) return;
    setDecision(null);
    const id = sessionId.current;
    const version = loadVersion.current;
    busyRef.current = true;
    setBusy(true);
    setStatus("");
    const drainQueuedAfterBusy = (saved: boolean): boolean => {
      const pending = queuedRequest.current;
      if (!pending) return false;
      queuedRequest.current = null;
      if (saved) void changeImage(pending.next);
      else request.current(pending.next);
      return true;
    };
    try {
      const image = await exportPng();
      const copyError = await invoke<string | null>("commit_markup", image, {
        headers: { "x-session": String(id), "x-action": action },
      });
      if (version !== loadVersion.current) return;
      if (copyError) {
        // Reopen the committed pixels as a clean document before another copy.
        await loadImage(t("已保存，复制未完成 · {detail}", { detail: localizeMessage(copyError) }));
        return;
      }
      if (action === "copy") {
        setStatus(t("图片已复制"), 1200);
        busyRef.current = false;
        setBusy(false);
        drainQueuedAfterBusy(false);
        return;
      }
      if (queuedRequest.current) {
        busyRef.current = false;
        setBusy(false);
        drainQueuedAfterBusy(true);
        return;
      }
      setDone(true);
      setStatus(action === "both" ? t("已保存并复制") : redacted ? t("已保存，剪贴板未更新") : t("已存入历史记录"));
      doneTimer.current = window.setTimeout(() => {
        doneTimer.current = 0;
        if (version === loadVersion.current) void close();
      }, reducedMotion() ? 200 : DONE_MS);
    } catch (error) {
      if (version !== loadVersion.current) return;
      setStatus(localizeMessage(error instanceof Error ? error.message : String(error)), 4000);
      busyRef.current = false;
      setBusy(false);
      drainQueuedAfterBusy(false);
    }
  }

  async function close() {
    window.clearTimeout(doneTimer.current);
    doneTimer.current = 0;
    const id = sessionId.current;
    await invoke("annotate_close", { sessionId: id });
    if (sessionId.current !== id) return;
    ++loadVersion.current;
    loadingSession.current = false;
    busyRef.current = false;
    queuedRequest.current = null;
    sessionId.current = null;
    original.current = null;
    past.current = [];
    future.current = [];
    shapesRef.current = [];
    setShapesState([]);
    setDecision(null);
    setDone(false);
    setBusy(false);
    setReady(false);
    // This window is reused. Release full-size pixel buffers while hidden.
    const canvas = canvasRef.current;
    if (canvas) canvas.width = canvas.height = 0;
  }

  const [decision, setDecision] = useState<"save" | { next: string | null } | null>(null);
  async function changeImage(next: string | null) {
    if (busyRef.current || loadingSession.current) {
      queuedRequest.current = { next };
      return;
    }
    if (next && sessionId.current == null) return;
    const version = loadVersion.current;
    setDecision(null);
    try {
      if (!next) {
        await close();
        return;
      }
      busyRef.current = true;
      setBusy(true);
      await invoke("annotate_snapshot", { id: next, replacing: sessionId.current });
      // Read the committed session ID before taking the next queued request.
      if (version === loadVersion.current) await loadImage();
    } catch (error) {
      if (version !== loadVersion.current) return;
      const message = localizeMessage(error instanceof Error ? error.message : String(error));
      // A queued replacement can run before the current bitmap was decoded.
      // Otherwise keep the current canvas, including any unsaved edits.
      if (next && !original.current) {
        await loadImage(message);
        return;
      }
      busyRef.current = false;
      setBusy(false);
      setStatus(message, 4000);
      const pending = queuedRequest.current;
      queuedRequest.current = null;
      if (pending) request.current(pending.next);
    }
  }
  const request = useRef<(next: string | null) => void>(() => {});
  request.current = (next) => {
    if (doneTimer.current) {
      window.clearTimeout(doneTimer.current);
      doneTimer.current = 0;
      busyRef.current = false;
      setBusy(false);
      setDone(false);
      void changeImage(next);
      return;
    }
    if (busyRef.current || loadingSession.current) {
      queuedRequest.current = { next };
      return;
    }
    if (dirty() || drag.current || cropDrag.current) setDecision({ next });
    else void changeImage(next);
  };
  useEffect(() => {
    const pending = listen<string | null>("markup-request", ({ payload }) => request.current(payload));
    return () => { void pending.then((off) => off()).catch(() => {}); };
  }, []);

  function onEscape() {
    if (loadingSession.current) {
      queuedRequest.current = { next: null };
      return;
    }
    if (busy) return;
    if (cancelDrag()) return;
    if (styleOpen) {
      setStyleOpen(false);
      return;
    }
    if (selectedRef.current != null) {
      select(null);
      return;
    }
    if (tool === "crop") {
      chooseTool("select");
      return;
    }
    const now = Date.now();
    const frame = view.current;
    const cropped = frame && original.current && (frame.width !== original.current.naturalWidth || frame.height !== original.current.naturalHeight);
    if ((!shapesRef.current.length && !cropped) || now - escArmedAt.current < ESC_CONFIRM_MS) {
      escArmedAt.current = 0;
      void close();
      return;
    }
    escArmedAt.current = now;
    setStatus(t("再按一次 Esc 放弃标注并关闭"), ESC_CONFIRM_MS);
  }

  const keyHandler = useRef<(event: KeyboardEvent) => void>(() => {});
  keyHandler.current = (event: KeyboardEvent) => {
    if (event.isComposing) return;
    const command = isMac ? event.metaKey : event.ctrlKey;
    const key = event.key.toLowerCase();
    if (decision) {
      if (command && key === "s") event.preventDefault();
      return;
    }
    // 粗细滑杆有焦点时，方向键、Home/End 归滑杆
    if (event.target instanceof HTMLInputElement && /^(Arrow|Home$|End$|Page)/.test(event.key)) return;
    const step = (event.shiftKey ? 10 : 1) * ratioRef.current;
    if (event.key === "Escape") {
      event.preventDefault();
      onEscape();
    } else if (command && key === "z") {
      event.preventDefault();
      if (event.shiftKey) redo();
      else undo();
    } else if (command && key === "y" && !isMac) {
      event.preventDefault();
      redo();
    } else if (command && key === "s") {
      event.preventDefault();
      if (!ready || busy || drag.current || cropDrag.current) return;
      if (redacted) setDecision("save");
      else void finish("save");
    } else if (command && (key === "c" || key === "enter")) {
      event.preventDefault();
      void finish(key === "c" ? "copy" : "both");
    } else if (command && key === "w") {
      event.preventDefault();
      request.current(null);
    } else if (command || event.altKey || !ready || busy) {
      return;
    } else if (event.key === "Delete" || event.key === "Backspace") {
      event.preventDefault();
      removeSelected();
    } else if (event.key.startsWith("Arrow") && tool === "crop" && event.target === canvasRef.current) {
      event.preventDefault();
      nudgeCrop(event.key, event.shiftKey);
    } else if (event.key.startsWith("Arrow") && selectedRef.current != null) {
      event.preventDefault();
      nudge(event.key === "ArrowLeft" ? -step : event.key === "ArrowRight" ? step : 0, event.key === "ArrowUp" ? -step : event.key === "ArrowDown" ? step : 0);
    } else if (!event.shiftKey && toolForKey(event)) {
      event.preventDefault();
      chooseTool(toolForKey(event)!);
    }
  };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => keyHandler.current(event);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // 弹层收起（点画布、点外面、Esc、换工具）时把还没记的粗细变化记上
  useEffect(() => {
    if (!styleOpen) endSize();
  }, [styleOpen]);

  // 点到弹层外面就收起（工具按钮自己的点击由 chooseTool 处理，不在这里重复拦截）
  useEffect(() => {
    if (!styleOpen) return;
    const onDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (stylePopRef.current?.contains(target)) return;
      if (target instanceof Element && target.closest("[data-tool='pen'], [data-tool='highlight'], [data-tool='mosaic']")) return;
      setStyleOpen(false);
    };
    window.addEventListener("pointerdown", onDown, true);
    return () => window.removeEventListener("pointerdown", onDown, true);
  }, [styleOpen]);

  // 弹层水平对准当前工具按钮，夹在窗口内；垂直悬浮在工具栏下方，不挤占图片
  useLayoutEffect(() => {
    if (!styleOpen) return;
    const place = () => {
      const root = rootRef.current;
      const pop = stylePopRef.current;
      const button = toolsRef.current?.querySelector<HTMLElement>(`[data-tool="${tool}"]`);
      if (!root || !pop || !button) return;
      // 打码样式切换时只有粗细滑杆伸缩，两个选项留在按钮下方。
      const bounds = button.getBoundingClientRect();
      const center = bounds.left + bounds.width / 2;
      const choices = pop.querySelector<HTMLElement>('[role="radiogroup"]');
      const half = pop.offsetWidth / 2;
      const anchor = choices ? choices.offsetLeft + choices.offsetWidth / 2 : half;
      const left = Math.max(8, Math.min(root.clientWidth - pop.offsetWidth - 8, center - anchor));
      setStyleX(left + half);
    };
    place();
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  }, [styleOpen, tool, ready, showSolid]);

  // 导出和「已保存」确认这一小会儿只拦操作（各命令自己看 busy），不把整条工具栏变灰，免得闪一下
  const locked = !ready || busy;
  const primaryLabel = redacted ? t("保存并复制") : t("保存");
  void historyTick;
  const toolButton = (value: Tool, label: string, icon: ReactNode) => (
    <button
      type="button"
      className={`an-btn is-icon${tool === value ? " is-on" : ""}`}
      data-tool={value}
      aria-label={label}
      title={`${label}  ${TOOL_ORDER.indexOf(value) + 1} / ${letterOf(value)}`}
      aria-pressed={tool === value}
      disabled={locked}
      onClick={() => chooseTool(value, true)}
    >
      {icon}
    </button>
  );
  const colorNames: Record<string, string> = {
    "#ff3b30": t("红色"), "#ffcc00": t("黄色"), "#34c759": t("绿色"), "#007aff": t("蓝色"), "#1d1d1f": t("黑色"), "#ffffff": t("白色"),
  };
  const editableStroke = activeBrush && selectedShape?.type === activeBrush ? selectedShape : null;
  const editableSized = activeSizedTool && selectedShape?.type === activeSizedTool ? selectedShape : null;
  const shownColor = editableStroke ? editableStroke.color : activeBrush ? brushStyles[activeBrush].color : DEFAULT_PEN_COLOR;
  const shownSize = editableSized
    ? editableSized.size
    : activeSizedTool === "mosaic"
      ? mosaicSize
      : activeSizedTool
        ? brushStyles[activeSizedTool].size
        : SIZE_DEFAULT;
  /** 粗细预览点：跟着粗细线性变大，最细时也看得见 */
  const dot = (value: number, base: number, max: number) => Math.min(max, base + strokeWidth(value, 1));
  const mosaicPreviewStep = `${(2.4 + (shownSize - SIZE_MIN) * 0.36).toFixed(2)}px`;

  return (
    <div ref={rootRef} inert={!!decision} className={`annotate-root${isMac ? " is-mac" : ""}${busy ? " is-busy" : ""}`}>
      {decision === "save" ? (
        <ConfirmDialog title={t("同时复制打码后的图片？")} body={t("仅保存不会更新剪贴板，直接粘贴可能发出原图。")}
          confirmLabel={t("保存并复制")} onConfirm={() => void finish("both")} onCancel={() => setDecision(null)}
          alternative={{ label: t("仅保存"), onClick: () => void finish("save") }} />
      ) : decision && <ConfirmDialog title={t("放弃未保存的标注？")} body={t("当前编辑内容将会丢失。")}
        confirmLabel={t("放弃标注")} onConfirm={() => void changeImage(decision.next)} onCancel={() => setDecision(null)} />}
      <header className="annotate-toolbar" data-tauri-drag-region>
        <div className="annotate-group is-tools" role="group" aria-label={t("标注工具")} ref={toolsRef}>
          {toolButton("select", t("选择"), <MousePointer2 aria-hidden="true" />)}
          <span className="annotate-sep" aria-hidden="true" />
          {toolButton("pen", t("画笔"), <PenLine aria-hidden="true" />)}
          {toolButton("highlight", t("荧光笔"), <Highlighter aria-hidden="true" />)}
          {toolButton("mosaic", showSolid ? t("实色遮盖") : t("马赛克"), showSolid
            ? <svg viewBox="0 0 16 16" aria-hidden="true"><rect x="1" y="2" width="14" height="12" rx="2" fill="currentColor" /></svg>
            : <MosaicIcon />)}
          <span className="annotate-sep" aria-hidden="true" />
          {toolButton("crop", t("裁剪"), <Crop aria-hidden="true" />)}
        </div>
        <span className="annotate-sep" aria-hidden="true" />
        <div className="annotate-group">
          <button type="button" className="an-btn is-icon" aria-label={t("撤销")} title={`${t("撤销")}  ${mod}Z`} disabled={locked || !past.current.length} onClick={undo}>
            <Undo2 aria-hidden="true" />
          </button>
          <button type="button" className="an-btn is-icon" aria-label={t("重做")} title={`${t("重做")}  ${shift}${mod}Z`} disabled={locked || !future.current.length} onClick={redo}>
            <Redo2 aria-hidden="true" />
          </button>
        </div>
        <span className="annotate-fill" data-tauri-drag-region />
        <div className="annotate-group is-actions">
          <button type="button" className="an-btn is-icon" disabled={locked} aria-label={t("复制")}
            title={t("复制") + "  " + mod + "C"} onClick={() => void finish("copy")}><Copy aria-hidden="true" /></button>
          {redacted && (
            <button type="button" className="an-btn" disabled={locked}
              title={t("仅保存不会更新剪贴板，直接粘贴可能发出原图。")} onClick={() => void finish("save")}>{t("仅保存")}</button>
          )}
          <button
            type="button"
            className={`an-btn is-primary${done ? " is-done" : ""}`}
            aria-label={primaryLabel}
            title={(redacted ? "" : t("保存") + "  " + mod + "S · ") + t("保存并复制") + "  " + mod + "↵"}
            disabled={locked}
            onClick={() => void finish(redacted ? "both" : "save")}
          >
            {done ? (
              <>
                <Check aria-hidden="true" className="an-check" />
                {t("已保存")}
              </>
            ) : primaryLabel}
          </button>
        </div>
      </header>
      {styleOpen && activeSizedTool && (
        <div
          ref={stylePopRef}
          className="annotate-pop"
          role="dialog"
          aria-label={activeBrush ? t("颜色和粗细") : t("打码样式")}
          style={{ left: styleX ?? undefined, visibility: styleX == null ? "hidden" : undefined }}
        >
          {activeBrush ? (
            <>
              <div className="annotate-swatches" role="radiogroup" aria-label={t("颜色")}>
                {COLORS.map((value) => (
                  <button
                    key={value}
                    type="button"
                    role="radio"
                    aria-checked={shownColor === value}
                    aria-label={colorNames[value]}
                    title={colorNames[value]}
                    className={`annotate-swatch${shownColor === value ? " is-on" : ""}`}
                    style={{ background: value }}
                    disabled={locked}
                    onClick={() => applyColor(value)}
                  />
                ))}
              </div>
              <span className="annotate-sep" aria-hidden="true" />
            </>
          ) : (
            <Choices
              ariaLabel={t("打码样式")}
              value={showSolid ? "solid" : "pixel"}
              options={[{ value: "pixel", label: t("马赛克") }, { value: "solid", label: t("实色遮盖") }]}
              onChange={changeMask}
            />
          )}
          {!showSolid && <div className="annotate-size">
            <input
              type="range"
              aria-label={t("粗细")}
              min={SIZE_MIN}
              max={SIZE_MAX}
              step={0.5}
              value={shownSize}
              disabled={locked}
              style={{ "--an-size": `${((shownSize - SIZE_MIN) / (SIZE_MAX - SIZE_MIN)) * 100}%` } as CSSProperties}
              onChange={(event) => applySize(Number(event.target.value))}
              onPointerUp={endSize}
              onKeyUp={endSize}
              onBlur={endSize}
            />
            <span className="annotate-size-preview" aria-hidden="true">
              {activeBrush ? (
                <span
                  style={{ width: dot(shownSize, 3, 16), height: dot(shownSize, 3, 16), background: shownColor }}
                />
              ) : (
                <span
                  className="is-mosaic"
                  style={{ "--mosaic-step": mosaicPreviewStep } as CSSProperties}
                />
              )}
            </span>
          </div>}
        </div>
      )}
      <div className="annotate-stage" ref={stageRef}>
        <canvas
          ref={canvasRef}
          aria-label={t("截图标注画布")}
          aria-describedby={tool === "crop" ? "annotate-crop-help" : undefined}
          className={`annotate-canvas${ready ? "" : " is-empty"}`}
          tabIndex={tool === "crop" && ready ? 0 : -1}
          style={display ? { width: display.width, height: display.height } : undefined}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={cancelDrag}
          onPointerLeave={onPointerLeave}
          onContextMenu={(event) => event.preventDefault()}
        />
        {tool === "crop" && (
          <p className="annotate-crop-help" id="annotate-crop-help">
            {t("松开即裁剪，可继续裁剪剩下的画面；方向键调整右下角，Shift 加方向键调整左上角。")}
          </p>
        )}
        {toast ? (
          <div key={toast.key} className={`annotate-status${toast.leaving ? " is-leaving" : ""}`} role="status">
            {toast.text}
          </div>
        ) : null}
      </div>
    </div>
  );
}
