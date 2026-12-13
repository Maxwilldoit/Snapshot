// 历史、剪贴板和回收站按同一段滚动距离换批，两端多留一些行供快速滚动和键盘聚焦。
const BAND_STEP = 360;
const OVERSCAN = 800;
export const VIRTUALIZE_THRESHOLD = 60;
export const CLIPBOARD_TEXT_HEIGHT = 40;
// 两行 20px 文字、3px 间距、上下各 10px 内边距和 1px 分隔线。
export const TRASH_ROW_HEIGHT = 64;

export function scrollBandAt(scrollTop: number) {
  return Math.max(0, Math.floor(scrollTop / BAND_STEP));
}

export function scrollBounds(band: number, viewportHeight: number) {
  return {
    top: band * BAND_STEP - OVERSCAN,
    bottom: (band + 1) * BAND_STEP + viewportHeight + OVERSCAN,
  };
}
