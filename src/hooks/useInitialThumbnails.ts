import { useLayoutEffect, type RefObject } from "react";

const MAX_THUMBNAIL_WAIT_MS = 180;

/** 刚启动就换页时，首屏尚未预热的图一起亮出。慢图、滚动都不能挡住列表。 */
export function useInitialThumbnails(root: RefObject<HTMLElement | null>, ready: boolean) {
  useLayoutEffect(() => {
    const list = root.current;
    if (!ready || !list) return;
    const images = list.getElementsByTagName("img");
    if (images.length < 2 || typeof images[0].decode !== "function") return;
    const visible: HTMLImageElement[] = [];
    const bounds = list.getBoundingClientRect();
    for (const image of images) {
      const rect = image.getBoundingClientRect();
      if (rect.top >= bounds.bottom) break;
      if (rect.bottom > bounds.top) visible.push(image);
    }
    const pending = visible.filter((image) => !image.complete);
    if (pending.length < 2) return;

    const reveal = () => {
      if (!visible.length) return;
      window.clearTimeout(timeout);
      list.removeEventListener("scroll", reveal);
      for (const image of visible) image.style.removeProperty("opacity");
      visible.length = 0;
    };
    const timeout = window.setTimeout(reveal, MAX_THUMBNAIL_WAIT_MS);
    list.addEventListener("scroll", reveal, { once: true, passive: true });
    for (const image of visible) image.style.opacity = "0";
    void Promise.allSettled(pending.map((image) => {
      image.loading = "eager";
      return image.decode();
    })).then(reveal);
    return reveal;
  }, [root, ready]);
}
