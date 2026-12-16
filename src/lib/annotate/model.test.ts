import { describe, expect, it } from "vitest";
import {
  DEFAULT_HIGHLIGHT_COLOR,
  DEFAULT_PEN_COLOR,
  SIZE_DEFAULT,
  SIZE_MAX,
  SIZE_MIN,
  clampSize,
  commitCrop,
  cropBounds,
  handleAt,
  highlightWidth,
  hits,
  isTooSmall,
  mosaicBlock,
  moveShape,
  pixelate,
  resizeShape,
  squareFrom,
  strokeWidth,
  topHit,
  type MosaicShape,
  type StrokeShape,
} from "./model";

const mosaic: MosaicShape = { id: 1, type: "mosaic", solid: false, size: SIZE_DEFAULT, x: 100, y: 100, w: 200, h: 100 };
const penStroke: StrokeShape = {
  id: 2,
  type: "pen",
  color: DEFAULT_PEN_COLOR,
  size: SIZE_DEFAULT,
  points: [{ x: 0, y: 0 }, { x: 100, y: 0 }],
};

describe("标注对象", () => {
  it("画笔默认黑色，荧光笔默认黄色", () => {
    expect(DEFAULT_PEN_COLOR).toBe("#1d1d1f");
    expect(DEFAULT_HIGHLIGHT_COLOR).toBe("#ffcc00");
  });

  it("⇧ 约束：马赛克选区变正方形", () => {
    expect(squareFrom({ x: 0, y: 0 }, { x: 40, y: -10 })).toEqual({ x: 40, y: -40 });
  });

  it("连续裁剪：选区换算回原图坐标，取景框只收紧不越界", () => {
    const full = { x: 0, y: 0, width: 200, height: 100 };
    const first = commitCrop(full, cropBounds({ x: 30, y: 16 }, { x: 130, y: 76 }, 200, 100));
    expect(first).toEqual({ x: 30, y: 16, width: 100, height: 60 });
    const second = commitCrop(first, cropBounds({ x: 20, y: 20 }, { x: 80, y: 50 }, 100, 60));
    expect(second).toEqual({ x: 50, y: 36, width: 60, height: 30 });
    expect(commitCrop(first, { x: -10, y: -10, w: 500, h: 500 })).toEqual(first);
    expect(commitCrop(first, { x: 99.4, y: 59.4, w: 0.2, h: 0.2 })).toEqual({ x: 129, y: 75, width: 1, height: 1 });
  });

  it("马赛克认整块区域；画笔与荧光笔按各自笔宽命中", () => {
    expect(hits(mosaic, { x: 200, y: 150 }, 6, 1)).toBe(true);
    expect(hits(mosaic, { x: 50, y: 50 }, 6, 1)).toBe(false);
    expect(hits(penStroke, { x: 50, y: 5 }, 6, 1)).toBe(true);
    expect(hits(penStroke, { x: 50, y: 15 }, 6, 1)).toBe(false);
    const highlight: StrokeShape = { ...penStroke, id: 3, type: "highlight", color: DEFAULT_HIGHLIGHT_COLOR };
    expect(hits(highlight, { x: 50, y: 15 }, 6, 1)).toBe(true);
    expect(topHit([penStroke, mosaic], { x: 100, y: 100 }, 6, 1)?.id).toBe(1);
  });

  it("粗细是线性的：2/4/7 和原来的细/中/粗一样大，超出范围收回来", () => {
    expect([2, 4, 7].map((size) => strokeWidth(size, 1))).toEqual([2, 4, 7]);
    expect([2, 4, 7].map((size) => highlightWidth(size, 1))).toEqual([12, 20, 32]);
    expect([2, 4, 7].map((size) => mosaicBlock(size, 1))).toEqual([6, 10, 16]);
    expect(clampSize(0)).toBe(SIZE_MIN);
    expect(clampSize(99)).toBe(SIZE_MAX);
    expect(clampSize(Number.NaN)).toBe(SIZE_DEFAULT);
  });

  it("移动整个对象；拖马赛克四角以对角为锚点，翻过去也保持正的宽高", () => {
    expect(moveShape(mosaic, 10, -5)).toMatchObject({ x: 110, y: 95, w: 200, h: 100 });
    expect(moveShape(penStroke, 5, 5).points).toEqual([{ x: 5, y: 5 }, { x: 105, y: 5 }]);
    expect(handleAt(mosaic, { x: 302, y: 198 }, 8)).toBe("se");
    expect(handleAt(penStroke, { x: 0, y: 0 }, 8)).toBeNull();
    expect(resizeShape(mosaic, "se", { x: 400, y: 260 }, false)).toMatchObject({ x: 100, y: 100, w: 300, h: 160 });
    expect(resizeShape(mosaic, "se", { x: 50, y: 50 }, false)).toMatchObject({ x: 50, y: 50, w: 50, h: 50 });
    expect(resizeShape(mosaic, "se", { x: 400, y: 150 }, true)).toMatchObject({ w: 300, h: 300 });
  });

  it("误点不算对象", () => {
    expect(isTooSmall({ ...mosaic, w: 1, h: 2 }, 3)).toBe(true);
    expect(isTooSmall(mosaic, 3)).toBe(false);
    expect(isTooSmall({ id: 4, type: "pen", color: "#000", size: 1, points: [{ x: 0, y: 0 }] }, 3)).toBe(true);
  });

  it("马赛克把每块改成平均色，原来的细节无法还原", () => {
    const data = new Uint8ClampedArray([
      0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 255, 255, 0, 0, 255,
      255, 255, 255, 255, 0, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
    ]);
    pixelate(data, 4, 2, 2);
    const pixel = (x: number, y: number) => Array.from(data.slice((y * 4 + x) * 4, (y * 4 + x) * 4 + 4));
    for (const [x, y] of [[0, 0], [1, 0], [0, 1], [1, 1]]) expect(pixel(x, y)).toEqual([128, 128, 128, 255]);
    for (const [x, y] of [[2, 0], [3, 1]]) expect(pixel(x, y)).toEqual([255, 0, 0, 255]);
  });
});
