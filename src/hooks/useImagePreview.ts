import { useCallback, useEffect, useRef, useState } from "react";
import type { HoverPreviewAnchor, LibraryImage } from "../components/HoverPreview";

/** 剪贴板和回收站只在缩略图上预览。滚动经过的图片不请求原图。 */
export function useImagePreview(kind: LibraryImage["kind"]) {
  const [hoverAnchor, setHoverAnchor] = useState<HoverPreviewAnchor | null>(null);
  const scrollUntil = useRef(0);
  const dismissHover = useCallback(() => setHoverAnchor(null), []);
  const onPreviewScroll = useCallback(() => {
    scrollUntil.current = performance.now() + 140;
    dismissHover();
  }, [dismissHover]);

  const handleHoverStart = useCallback((
    { id, width, height }: Omit<LibraryImage, "kind">,
    node: HTMLElement,
    pointerX?: number,
    actions?: Element | null,
  ) => {
    if (!node.isConnected || (pointerX !== undefined && performance.now() < scrollUntil.current)) return;
    setHoverAnchor({
      item: { kind, id, width, height },
      rect: node.getBoundingClientRect(),
      pointerX,
      rightLimit: actions?.getBoundingClientRect().left,
    });
  }, [kind]);

  const handleHoverEnd = useCallback((id: string) => {
    setHoverAnchor((current) => current?.item.id === id ? null : current);
  }, []);

  useEffect(() => {
    if (!hoverAnchor) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") dismissHover();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("blur", dismissHover);
    window.addEventListener("resize", dismissHover);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("blur", dismissHover);
      window.removeEventListener("resize", dismissHover);
    };
  }, [hoverAnchor, dismissHover]);

  return { hoverAnchor, handleHoverStart, handleHoverEnd, dismissHover, onPreviewScroll };
}
