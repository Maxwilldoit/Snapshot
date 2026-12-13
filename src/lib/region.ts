export type Point = { x: number; y: number };
export type Region = { start: Point; end: Point };
export type Extent = { width: number; height: number };

const clamp = (value: number, min: number, max: number) => Math.max(min, Math.min(value, max));

export function pixelPoint(point: Point, size: Extent): Point {
  return {
    x: clamp(Math.round(point.x), 0, size.width),
    y: clamp(Math.round(point.y), 0, size.height),
  };
}

// Keep both corners in source pixels so a reversed selection and a mixed-DPI display behave identically.
export function moveRegion({ start, end }: Region, delta: Point, size: Extent): Region {
  const x = clamp(delta.x, -Math.min(start.x, end.x), size.width - Math.max(start.x, end.x));
  const y = clamp(delta.y, -Math.min(start.y, end.y), size.height - Math.max(start.y, end.y));
  return { start: { x: start.x + x, y: start.y + y }, end: { x: end.x + x, y: end.y + y } };
}

export function regionBox({ start, end }: Region, scale: Point) {
  return {
    left: Math.min(start.x, end.x) / scale.x,
    top: Math.min(start.y, end.y) / scale.y,
    width: Math.abs(start.x - end.x) / scale.x,
    height: Math.abs(start.y - end.y) / scale.y,
  };
}

export function sizePosition(box: ReturnType<typeof regionBox>, screen: Extent) {
  const left = clamp(box.left, 8, screen.width - 136);
  if (box.top >= 38) return { left, top: box.top - 34 };
  const below = box.top + box.height + 8;
  if (below + 30 <= screen.height) return { left, top: below };
  const right = box.left + box.width + 8;
  if (right + 136 <= screen.width) return { left: right, top: 8 };
  if (box.left >= 144) return { left: box.left - 136, top: 8 };
  return { left, top: 8 };
}
