import { renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useInitialThumbnails } from "./useInitialThumbnails";

function fixture() {
  const list = document.createElement("div");
  list.getBoundingClientRect = () => new DOMRect(0, 0, 320, 120);
  const images = [0, 40, 80, 120].map((top) => {
    const image = new Image();
    image.src = "/thumb-" + top;
    image.getBoundingClientRect = () => new DOMRect(0, top, 50, 40);
    image.decode = vi.fn(() => new Promise<void>(() => {}));
    list.append(image);
    return image;
  });
  const root = { current: list };
  const show = () => renderHook(() => useInitialThumbnails(root, true));
  const opacity = () => images.map((image) => image.style.opacity);
  return { list, images, show, opacity };
}

describe("initial thumbnail presentation", () => {
  it("reveals the visible batch together even if one image fails, without starting offscreen images", async () => {
    const { images, show, opacity } = fixture();
    let finish!: () => void;
    images[0].decode = () => Promise.resolve();
    images[1].decode = () => Promise.reject(new Error("unreadable"));
    images[2].decode = () => new Promise((resolve) => { finish = resolve; });
    show();
    await Promise.resolve();
    expect(opacity()).toEqual(["0", "0", "0", ""]);
    expect(images[3].decode).not.toHaveBeenCalled();
    finish();
    await vi.waitFor(() => expect(opacity()).toEqual(["", "", "", ""]));
  });

  it.each(["scroll", "timeout", "unmount"])("releases slow images on %s", (reason) => {
    vi.useFakeTimers();
    const { list, show, opacity } = fixture();
    const { unmount } = show();
    expect(opacity()[0]).toBe("0");
    if (reason === "scroll") list.dispatchEvent(new Event("scroll"));
    if (reason === "timeout") vi.advanceTimersByTime(180);
    if (reason === "unmount") unmount();
    expect(opacity()).toEqual(["", "", "", ""]);
    expect(vi.getTimerCount()).toBe(0);
  });
});
