/**
 * 标注的对象模型：每一笔都是可再编辑的对象，坐标是原图像素。
 * 画布只在显示和导出时把它们画出来（render.ts），原图像素从不被改写。
 */

export type Tool = "select" | "pen" | "highlight" | "mosaic" | "crop";
export type BrushTool = "pen" | "highlight";
/** 粗细：线条的逻辑点数（1–12，线性），荧光笔与马赛克块按它等比换算 */
export type Size = number;
export type Point = { x: number; y: number };

export type StrokeShape = { id: number; type: BrushTool; color: string; size: Size; points: Point[] };
export type MosaicShape = { id: number; type: "mosaic"; solid: boolean; size: Size; x: number; y: number; w: number; h: number };
export type Shape = StrokeShape | MosaicShape;

export type Handle = "nw" | "ne" | "sw" | "se";
export type Rect = { x: number; y: number; w: number; h: number };

/** 6 个预设色：画笔默认黑色，荧光笔默认黄色；各自独立记忆 */
export const COLORS = ["#ff3b30", "#ffcc00", "#34c759", "#007aff", "#1d1d1f", "#ffffff"] as const;
export const DEFAULT_PEN_COLOR = "#1d1d1f";
export const DEFAULT_HIGHLIGHT_COLOR = "#ffcc00";

/** 粗细滑杆的范围（逻辑点）；默认 4，相当于原来的「中」 */
export const SIZE_MIN = 1;
export const SIZE_MAX = 12;
export const SIZE_DEFAULT = 4;
export const clampSize = (value: number) => (Number.isFinite(value) ? Math.min(SIZE_MAX, Math.max(SIZE_MIN, value)) : SIZE_DEFAULT);

/** 都是粗细的线性函数（逻辑点，乘以截图的像素密度得到原图像素） */
export const strokeWidth = (size: Size, ratio: number) => size * ratio;
export const highlightWidth = (size: Size, ratio: number) => (size * 4 + 4) * ratio;
export const mosaicBlock = (size: Size, ratio: number) => Math.max(4, Math.round((size * 2 + 2) * ratio));

export const brushWidth = (shape: StrokeShape, ratio: number) =>
  shape.type === "pen" ? strokeWidth(shape.size, ratio) : highlightWidth(shape.size, ratio);

const normalize = (a: Point, b: Point): Rect => ({
  x: Math.min(a.x, b.x),
  y: Math.min(a.y, b.y),
  w: Math.abs(b.x - a.x),
  h: Math.abs(b.y - a.y),
});

export function cropBounds(start: Point, end: Point, width: number, height: number): Rect {
  const clamp = (point: Point) => ({
    x: Math.max(0, Math.min(width, Math.round(point.x))),
    y: Math.max(0, Math.min(height, Math.round(point.y))),
  });
  return normalize(clamp(start), clamp(end));
}

/** 连续裁剪：每次提交都把选区外的部分裁掉；撤销恢复的是上一个取景框 */
export type Viewport = { x: number; y: number; width: number; height: number };

/** 松手时把裁剪落到取景框上：选区换算回原图坐标，取整后不会越出上一个取景框 */
export function commitCrop(view: Viewport, selection: Rect): Viewport {
  const x = Math.min(view.x + view.width, Math.max(view.x, view.x + Math.round(selection.x)));
  const y = Math.min(view.y + view.height, Math.max(view.y, view.y + Math.round(selection.y)));
  return {
    x,
    y,
    width: Math.max(1, Math.min(view.x + view.width - x, Math.round(selection.w))),
    height: Math.max(1, Math.min(view.y + view.height - y, Math.round(selection.h))),
  };
}

/** ⇧：马赛克选区约束成正方形 */
export function squareFrom(anchor: Point, point: Point): Point {
  const dx = point.x - anchor.x;
  const dy = point.y - anchor.y;
  const side = Math.max(Math.abs(dx), Math.abs(dy));
  return { x: anchor.x + Math.sign(dx || 1) * side, y: anchor.y + Math.sign(dy || 1) * side };
}

/** 对象的外框（原图像素） */
export function bounds(shape: Shape, ratio: number): Rect {
  if (shape.type === "mosaic") {
    return { x: shape.x, y: shape.y, w: shape.w, h: shape.h };
  }
  const xs = shape.points.map((point) => point.x);
  const ys = shape.points.map((point) => point.y);
  const half = brushWidth(shape, ratio) / 2;
  return {
    x: Math.min(...xs) - half,
    y: Math.min(...ys) - half,
    w: Math.max(...xs) - Math.min(...xs) + half * 2,
    h: Math.max(...ys) - Math.min(...ys) + half * 2,
  };
}

function distanceToSegment(point: Point, a: Point, b: Point) {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const lengthSq = dx * dx + dy * dy;
  const t = lengthSq ? Math.max(0, Math.min(1, ((point.x - a.x) * dx + (point.y - a.y) * dy) / lengthSq)) : 0;
  return Math.hypot(point.x - (a.x + t * dx), point.y - (a.y + t * dy));
}

const inside = (point: Point, rect: Rect, pad = 0) =>
  point.x >= rect.x - pad && point.x <= rect.x + rect.w + pad && point.y >= rect.y - pad && point.y <= rect.y + rect.h + pad;

/** 点中了这个对象没有：马赛克认整块区域，画笔/荧光笔认笔迹附近。`tolerance` 是原图像素。 */
export function hits(shape: Shape, point: Point, tolerance: number, ratio: number) {
  if (shape.type === "mosaic") {
    return inside(point, shape, tolerance / 2);
  }
  const reach = tolerance + brushWidth(shape, ratio) / 2;
  if (shape.points.length === 1) return Math.hypot(point.x - shape.points[0].x, point.y - shape.points[0].y) <= reach;
  return shape.points.some((p, index) => index > 0 && distanceToSegment(point, shape.points[index - 1], p) <= reach);
}

/** 最上面那个被点中的对象 */
export function topHit(shapes: Shape[], point: Point, tolerance: number, ratio: number) {
  for (let index = shapes.length - 1; index >= 0; index -= 1) {
    if (hits(shapes[index], point, tolerance, ratio)) return shapes[index];
  }
  return null;
}

/** 可拖的把手：马赛克块四个角可缩放；笔迹整体移动 */
export function handles(shape: Shape): Array<{ handle: Handle; point: Point }> {
  if (shape.type === "mosaic") {
    return [
      { handle: "nw", point: { x: shape.x, y: shape.y } },
      { handle: "ne", point: { x: shape.x + shape.w, y: shape.y } },
      { handle: "sw", point: { x: shape.x, y: shape.y + shape.h } },
      { handle: "se", point: { x: shape.x + shape.w, y: shape.y + shape.h } },
    ];
  }
  return [];
}

export function handleAt(shape: Shape, point: Point, reach: number): Handle | null {
  return handles(shape).find((item) => Math.hypot(item.point.x - point.x, item.point.y - point.y) <= reach)?.handle ?? null;
}

export function moveShape<T extends Shape>(shape: T, dx: number, dy: number): T {
  if (shape.type === "mosaic") {
    return { ...shape, x: shape.x + dx, y: shape.y + dy };
  }
  return { ...shape, points: shape.points.map((point) => ({ x: point.x + dx, y: point.y + dy })) };
}

/** 拖把手：马赛克块以对角为锚点（⇧ 保持正方形） */
export function resizeShape<T extends Shape>(shape: T, handle: Handle, point: Point, constrain: boolean): T {
  if (shape.type !== "mosaic") return shape;
  const anchor = {
    x: handle === "nw" || handle === "sw" ? shape.x + shape.w : shape.x,
    y: handle === "nw" || handle === "ne" ? shape.y + shape.h : shape.y,
  };
  return { ...shape, ...normalize(anchor, constrain ? squareFrom(anchor, point) : point) };
}

/** 太小的拖拽（基本是误点）不算一个对象 */
export function isTooSmall(shape: Shape, minimum: number) {
  if (shape.type === "mosaic") return Math.min(shape.w, shape.h) < minimum;
  if (shape.points.length < 2) return true;
  const xs = shape.points.map((point) => point.x);
  const ys = shape.points.map((point) => point.y);
  return Math.max(Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys)) < minimum;
}

/**
 * 原地打马赛克：每块取平均色填满整块。导出时作用在原图像素上，原来的内容无法还原。
 * `data` 是 RGBA，宽高为区域大小。
 */
export function pixelate(data: Uint8ClampedArray, width: number, height: number, block: number) {
  const size = Math.max(1, Math.round(block));
  for (let top = 0; top < height; top += size) {
    for (let left = 0; left < width; left += size) {
      const bottom = Math.min(height, top + size);
      const right = Math.min(width, left + size);
      let r = 0, g = 0, b = 0, a = 0;
      const count = (bottom - top) * (right - left);
      for (let y = top; y < bottom; y += 1) {
        for (let x = left; x < right; x += 1) {
          const index = (y * width + x) * 4;
          r += data[index]; g += data[index + 1]; b += data[index + 2]; a += data[index + 3];
        }
      }
      r = Math.round(r / count); g = Math.round(g / count); b = Math.round(b / count); a = Math.round(a / count);
      for (let y = top; y < bottom; y += 1) {
        for (let x = left; x < right; x += 1) {
          const index = (y * width + x) * 4;
          data[index] = r; data[index + 1] = g; data[index + 2] = b; data[index + 3] = a;
        }
      }
    }
  }
}
