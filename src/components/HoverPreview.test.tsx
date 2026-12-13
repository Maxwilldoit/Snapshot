import { describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { HoverPreview, computeHoverPreviewBox } from "./HoverPreview";
import { setupTauriMock } from "../test/tauri";
import type { MediaItem } from "../lib/mediaTimeline";

const makeItem = (overrides: Partial<MediaItem> = {}): MediaItem => ({
  id: "shot-1",
  kind: "snapshot",
  fileName: "shot-1.webp",
  appName: "Figma",
  width: 1920,
  height: 1080,
  sizeBytes: 256 * 1024,
  createdAt: new Date(2026, 10, 18, 12, 30).getTime(),
  ...overrides,
});

describe("HoverPreview geometry and rendering", () => {
  it("opens on the right when the hovered tile sits in the left portion of the window", () => {
    const box = computeHoverPreviewBox(
      {
        item: makeItem(),
        rect: { left: 204, top: 120, right: 384, bottom: 260, width: 180, height: 140 },
      },
      { width: 960, height: 600 },
    );
    expect(box.side).toBe("right");
    expect(box.left).toBeGreaterThanOrEqual(396);
    expect(box.left + box.cardWidth).toBeLessThanOrEqual(948);
  });

  it("opens on the left when the hovered tile sits near the right edge", () => {
    const box = computeHoverPreviewBox(
      {
        item: makeItem(),
        rect: { left: 720, top: 120, right: 930, bottom: 260, width: 210, height: 140 },
      },
      { width: 960, height: 600 },
    );
    expect(box.side).toBe("left");
    expect(box.left + box.cardWidth).toBeLessThanOrEqual(708);
    expect(box.left).toBeGreaterThanOrEqual(12);
  });

  it("keeps the restore and delete buttons visible beside an archived image", () => {
    const box = computeHoverPreviewBox(
      {
        item: { id: "123-1-0", kind: "trash-image", width: 1920, height: 1080 },
        rect: { left: 198, top: 72, right: 264, bottom: 114, width: 66, height: 42 },
        rightLimit: 876,
      },
      { width: 960, height: 580 },
    );
    expect(box.left).toBe(276);
    expect(box.left + box.cardWidth).toBe(876 - 12);
  });

  it("keeps small screenshots at 1:1 pixel dimensions without upscaling blur", () => {
    const box = computeHoverPreviewBox(
      {
        item: makeItem({ width: 160, height: 90 }),
        rect: { left: 204, top: 120, right: 364, bottom: 210, width: 160, height: 90 },
      },
      { width: 960, height: 600 },
    );
    expect(box.mediaWidth).toBe(160);
    expect(box.mediaHeight).toBe(90);
    expect(box.cardWidth).toBe(160 + box.padding * 2);
    expect(box.top).toBe(165 - 90 / 2 - box.padding);
  });

  it("uses the available height for tall images without a footer or minimum width", () => {
    const box = computeHoverPreviewBox(
      {
        item: makeItem({ width: 100, height: 2000 }),
        rect: { left: 204, top: 120, right: 384, bottom: 260, width: 180, height: 140 },
      },
      { width: 960, height: 600 },
    );
    expect(box.top).toBe(12);
    expect(box.mediaHeight + box.padding * 2).toBe(600 - 24);
    expect(box.mediaWidth).toBe(Math.round(box.mediaHeight / 20));
    expect(box.cardWidth).toBe(box.mediaWidth + box.padding * 2);
  });

  it("keeps the preview away from the pointer on a full-width thumbnail in a narrow window", () => {
    const box = computeHoverPreviewBox(
      {
        item: makeItem(),
        rect: { left: 0, top: 0, right: 320, bottom: 180, width: 320, height: 180 },
        pointerX: 160,
      },
      { width: 320, height: 240 },
    );
    expect(box.left).toBeGreaterThan(160);
    expect(box.left + box.cardWidth).toBeLessThanOrEqual(308);
  });

  it("shows only the screenshot, keeping the thumbnail until the original loads", () => {
    setupTauriMock(() => undefined);
    render(
      <HoverPreview
        anchor={{
          item: makeItem(),
          rect: { left: 204, top: 120, right: 384, bottom: 260, width: 180, height: 140 },
        }}
      />,
    );
    const tip = screen.getByRole("tooltip");
    expect(tip.textContent).toBe("");
    expect(tip.getAttribute("aria-label")).toBe("图片 1920 × 1080");
    expect(tip.querySelector(".hover-preview-foot")).toBeNull();
    expect(tip.querySelectorAll("img")).toHaveLength(2);
    expect(tip.querySelector("img.hover-preview-thumb")?.getAttribute("src")).toContain("thumb");
    const full = tip.querySelector<HTMLImageElement>("img.hover-preview-full");
    expect(full?.src).toContain("snapshot");
    expect(full?.classList.contains("is-loaded")).toBe(false);
    fireEvent.load(full!);
    expect(full?.classList.contains("is-loaded")).toBe(true);
  });

  it.each([
    { appId: "/usr/bin/figma", iconRoute: "/app-icon/" },
    { appId: undefined, iconRoute: "/app-name-icon/" },
  ])("keeps recording metadata if the $iconRoute source icon fails", ({ appId, iconRoute }) => {
    setupTauriMock(() => undefined);
    render(
      <HoverPreview
        anchor={{
          item: makeItem({ kind: "recording", fileName: "clip.mp4", favorite: true, appId }),
          rect: { left: 204, top: 120, right: 384, bottom: 260, width: 180, height: 140 },
        }}
      />,
    );
    const tip = screen.getByRole("tooltip");
    const icon = tip.querySelector<HTMLImageElement>("img.hover-preview-app-icon");
    expect(icon).not.toBeNull();
    if (!icon) throw new Error("Missing source app icon");
    expect(decodeURIComponent(icon.src)).toContain(iconRoute);
    expect(icon.alt).toBe("");
    fireEvent.error(icon);
    expect(tip.querySelector("img.hover-preview-app-icon")).toBeNull();
    expect(tip.textContent).toContain("1920 × 1080 · MP4 · 256 KB");
    expect(tip.querySelector("video")?.muted).toBe(true);
    expect(tip.querySelector("time")).toBeTruthy();
    expect(screen.getByLabelText("已收藏")).toBeTruthy();
  });

  it("renders lossless clipboard image previews without a source app icon", () => {
    setupTauriMock(() => undefined);
    render(
      <HoverPreview
        anchor={{
          item: {
            id: "clip-99",
            kind: "clipboard-image",
            width: 1440,
            height: 900,
          },
          rect: { left: 260, top: 140, right: 362, bottom: 204, width: 102, height: 64 },
        }}
      />,
    );
    const tip = screen.getByRole("tooltip");
    expect(tip.querySelector("img.hover-preview-app-icon")).toBeNull();
    expect(tip.textContent).toBe("");
    expect(tip.querySelector(".hover-preview-foot")).toBeNull();
    const thumb = tip.querySelector<HTMLImageElement>("img.hover-preview-thumb");
    const full = tip.querySelector<HTMLImageElement>("img.hover-preview-full");
    expect(thumb?.src).toContain("clipboard-thumb");
    expect(full?.src).toContain("clipboard");
    expect(full?.src).not.toContain("clipboard-thumb");
  });
});
