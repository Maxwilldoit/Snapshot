export type PinSize = { width: number; height: number };

const railDepth = 40;
const railLength = 66;

// 逻辑像素。只向右或向下扩窗，保持贴图的左上角和缩放比例不变。
export function pinLayout(image: PinSize, space: PinSize) {
  const { width, height } = image;
  const fitsRight = space.width - width >= railDepth && space.height >= railLength;
  const fitsBelow = space.height - height >= railDepth && space.width >= railLength;
  // 超大原图可能占满两个方向，保留原生右键菜单和快捷键，不显示半截按钮。
  if (!fitsRight && !fitsBelow) return null;
  if (fitsBelow && (height < railLength || !fitsRight)) {
    return {
      side: "bottom", width: Math.max(width, railLength), height: height + railDepth,
      rail: { left: Math.max(0, Math.min(width, space.width) - railLength), top: height },
    };
  }
  return {
    side: "right", width: width + railDepth, height: Math.max(height, railLength),
    rail: { left: width, top: 0 },
  };
}
