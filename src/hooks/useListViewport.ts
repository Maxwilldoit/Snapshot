import { useCallback, useLayoutEffect, useState, type RefObject } from "react";
import { scrollBandAt, scrollBounds, VIRTUALIZE_THRESHOLD } from "../lib/listViewport";

export function useListViewport(root: RefObject<HTMLElement | null>, count: number) {
  const virtualized = count > VIRTUALIZE_THRESHOLD;
  const [band, setBand] = useState(0);
  const [height, setHeight] = useState(() => window.innerHeight);
  const syncScroll = useCallback(() => {
    if (virtualized && root.current) setBand(scrollBandAt(root.current.scrollTop));
  }, [root, virtualized]);

  // 删除尾部或筛选后，浏览器会把滚动位置收回到新的范围。
  useLayoutEffect(syncScroll, [syncScroll, count]);
  useLayoutEffect(() => {
    const element = root.current;
    if (!element || !virtualized) return;
    const measure = () => {
      if (element.clientHeight > 0) setHeight(element.clientHeight);
      syncScroll();
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [root, syncScroll, virtualized]);

  return { virtualized, syncScroll, ...scrollBounds(band, height) };
}
