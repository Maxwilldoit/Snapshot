import {
  bounds,
  brushWidth,
  handles,
  mosaicBlock,
  pixelate,
  type Rect,
  type Shape,
} from "./model";

const SELECTION = "#007aff";
const HOVER = "rgba(0, 122, 255, 0.55)";

export type Scene = {
  image: CanvasImageSource;
  width: number;
  height: number;
  /** 取景框左上角在原图里的位置：连续裁剪后画布只显示这一块，标注仍用原图坐标 */
  offsetX?: number;
  offsetY?: number;
  shapes: Shape[];
  /** 截图的像素密度：标注的粗细按逻辑点换算到原图像素 */
  ratio: number;
  /** 只在屏幕上显示：选中框和把手。导出时不传 */
  selectedId?: number | null;
  /** 一个屏幕像素对应多少原图像素：选中框和把手在任何缩放下都保持同样粗细 */
  pixelsPerScreenPixel?: number;
  /** 以下只在屏幕上用的动效，导出时不传 */
  /** 鼠标下的对象：细蓝框提示「点得中」 */
  hoverId?: number | null;
  /** 刚出现 / 撤销恢复的对象淡入（0–1） */
  alpha?: Map<number, number>;
  /** 刚删掉 / 撤销掉的对象，按原来的层级淡出 */
  ghosts?: Array<{ shape: Shape; index: number; alpha: number }>;
  /** 选中框和把手出现的进度（0–1） */
  selectionProgress?: number;
};

function strokePath(ctx: CanvasRenderingContext2D, points: Array<{ x: number; y: number }>) {
  ctx.beginPath();
  ctx.moveTo(points[0].x, points[0].y);
  if (points.length === 1) {
    ctx.lineTo(points[0].x + 0.01, points[0].y);
  } else {
    // 用中点做二次曲线，手写线条不会有折角
    for (let index = 1; index < points.length - 1; index += 1) {
      const mid = { x: (points[index].x + points[index + 1].x) / 2, y: (points[index].y + points[index + 1].y) / 2 };
      ctx.quadraticCurveTo(points[index].x, points[index].y, mid.x, mid.y);
    }
    const last = points[points.length - 1];
    ctx.lineTo(last.x, last.y);
  }
  ctx.stroke();
}

/**
 * 马赛克：真正改写这块像素（取的是已经画好的画面），导出的图里看不出原来的内容。
 */
function drawMosaic(ctx: CanvasRenderingContext2D, box: Rect, block: number, scene: Scene, alpha: number) {
  const offsetX = scene.offsetX ?? 0;
  const offsetY = scene.offsetY ?? 0;
  const x = Math.max(offsetX, Math.floor(box.x));
  const y = Math.max(offsetY, Math.floor(box.y));
  const right = Math.min(offsetX + scene.width, Math.ceil(box.x + box.w));
  const bottom = Math.min(offsetY + scene.height, Math.ceil(box.y + box.h));
  if (right - x < 1 || bottom - y < 1) return;
  const region = ctx.getImageData(x - offsetX, y - offsetY, right - x, bottom - y);
  pixelate(region.data, region.width, region.height, block);
  if (alpha >= 1 || typeof document === "undefined") {
    ctx.putImageData(region, x - offsetX, y - offsetY);
    return;
  }
  const layer = document.createElement("canvas");
  layer.width = region.width;
  layer.height = region.height;
  const layerCtx = layer.getContext("2d");
  if (!layerCtx) return;
  layerCtx.putImageData(region, 0, 0);
  ctx.drawImage(layer, x - offsetX, y - offsetY);
}

function drawShape(ctx: CanvasRenderingContext2D, shape: Shape, scene: Scene, alpha = 1) {
  const { ratio } = scene;
  if (alpha <= 0) return;
  ctx.save();
  ctx.globalAlpha = alpha;
  if (shape.type === "mosaic") {
    if (shape.solid) {
      // 选区向外取整，不留半透明边缘。裁剪偏移由 renderScene 的变换处理。
      const x = Math.floor(shape.x);
      const y = Math.floor(shape.y);
      ctx.fillStyle = "#000000";
      ctx.fillRect(x, y, Math.ceil(shape.x + shape.w) - x, Math.ceil(shape.y + shape.h) - y);
    } else {
      drawMosaic(ctx, shape, mosaicBlock(shape.size, ratio), scene, alpha);
    }
    ctx.restore();
    return;
  }
  if (shape.points.length) {
    ctx.strokeStyle = shape.color;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    if (shape.type === "highlight") {
      // 荧光笔：正片叠底，压在文字上文字仍然清楚
      ctx.globalAlpha = 0.4 * alpha;
      ctx.globalCompositeOperation = "multiply";
    }
    ctx.lineWidth = brushWidth(shape, ratio);
    strokePath(ctx, shape.points);
  }
  ctx.restore();
}

function drawHover(ctx: CanvasRenderingContext2D, shape: Shape, scene: Scene) {
  const unit = scene.pixelsPerScreenPixel ?? 1;
  const box = bounds(shape, scene.ratio);
  const pad = 4 * unit;
  ctx.save();
  ctx.strokeStyle = HOVER;
  ctx.lineWidth = unit;
  ctx.strokeRect(box.x - pad, box.y - pad, box.w + pad * 2, box.h + pad * 2);
  ctx.restore();
}

function drawSelection(ctx: CanvasRenderingContext2D, shape: Shape, scene: Scene) {
  const unit = scene.pixelsPerScreenPixel ?? 1;
  const box = bounds(shape, scene.ratio);
  const pad = 4 * unit;
  const progress = Math.max(0, Math.min(1, scene.selectionProgress ?? 1));
  ctx.save();
  ctx.globalAlpha = progress;
  ctx.strokeStyle = SELECTION;
  ctx.lineWidth = unit;
  ctx.setLineDash([4 * unit, 3 * unit]);
  ctx.strokeRect(box.x - pad, box.y - pad, box.w + pad * 2, box.h + pad * 2);
  ctx.setLineDash([]);
  for (const { point } of handles(shape)) {
    ctx.beginPath();
    ctx.arc(point.x, point.y, 4.5 * unit * (0.55 + 0.45 * progress), 0, Math.PI * 2);
    ctx.fillStyle = "#ffffff";
    ctx.fill();
    ctx.lineWidth = 1.5 * unit;
    ctx.stroke();
  }
  ctx.restore();
}

/** 画一帧：原图 + 按顺序的所有标注（+ 屏幕上才有的选中框） */
export function renderScene(ctx: CanvasRenderingContext2D, scene: Scene) {
  const offsetX = scene.offsetX ?? 0;
  const offsetY = scene.offsetY ?? 0;
  // 平移到取景框坐标系：标注、选中框都用原图坐标，马赛克读写像素时自己换算回画布坐标
  ctx.setTransform(1, 0, 0, 1, -offsetX, -offsetY);
  ctx.clearRect(offsetX, offsetY, scene.width, scene.height);
  // 底图也在平移后的坐标系里画：drawImage 的目的地同样受变换影响，写原图坐标才不会二次偏移
  ctx.drawImage(scene.image, offsetX, offsetY, scene.width, scene.height, offsetX, offsetY, scene.width, scene.height);
  const layers: Array<{ shape: Shape; alpha: number }> = scene.shapes.map((shape) => ({ shape, alpha: scene.alpha?.get(shape.id) ?? 1 }));
  // 淡出的对象插回原来的层级，盖在它上面的马赛克等不会跟着跳
  for (const ghost of [...(scene.ghosts ?? [])].sort((a, b) => a.index - b.index)) {
    layers.splice(Math.min(ghost.index, layers.length), 0, { shape: ghost.shape, alpha: ghost.alpha });
  }
  for (const { shape, alpha } of layers) drawShape(ctx, shape, scene, alpha);
  const hovered = scene.hoverId == null || scene.hoverId === scene.selectedId ? null : scene.shapes.find((shape) => shape.id === scene.hoverId);
  if (hovered) drawHover(ctx, hovered, scene);
  const selected = scene.selectedId == null ? null : scene.shapes.find((shape) => shape.id === scene.selectedId);
  if (selected) drawSelection(ctx, selected, scene);
}
