import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setupTauriMock, invokeArgs } from "../test/tauri";

afterEach(() => {
  vi.unstubAllGlobals();
});

async function windowFixture(label: string) {
  const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
  setupTauriMock((command, args) => {
    calls.push({ command, args: invokeArgs(args) });
  }, { currentWindow: label, shouldMockEvents: true });
  vi.resetModules();
  vi.stubGlobal("PointerEvent", MouseEvent);
  const { default: OverlayWindow } = await import("./OverlayWindow");
  const { container } = render(<OverlayWindow />);
  const surface = screen.getByRole("main");
  surface.setPointerCapture = vi.fn();
  const image = container.querySelector("img")!;
  Object.defineProperties(image, {
    naturalWidth: { value: innerWidth * 2 },
    naturalHeight: { value: innerHeight * 2 },
  });
  fireEvent.load(image);
  return { surface, image, commands: (name: string) => calls.filter((call) => call.command === name) };
}

describe("区域截图和桌面贴图", () => {
  it("反向选择时按物理像素微调，按两次回车只提交一次", async () => {
    const { surface, commands } = await windowFixture("region-21");
    expect(commands("show_overlay")).toHaveLength(1);
    fireEvent.pointerDown(surface, { clientX: 270, clientY: 130, button: 0 });
    fireEvent.pointerUp(surface, { clientX: 10, clientY: 30, shiftKey: true, button: 0 });
    expect(commands("finish_region")).toHaveLength(0);
    expect(screen.getByText("520 × 200")).toBeTruthy();
    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(screen.getByText("519 × 200")).toBeTruthy();
    fireEvent.keyDown(window, { key: "Enter" });
    fireEvent.keyDown(window, { key: "Enter" });
    expect(commands("finish_region")).toEqual([{
      command: "finish_region",
      args: { coords: [270 / innerWidth, 130 / innerHeight, 10.5 / innerWidth, 30 / innerHeight] },
    }]);
  });

  it("点击空区域和 Esc 取消不会生成截图", async () => {
    const { surface, commands } = await windowFixture("region-22");
    fireEvent.pointerDown(surface, { clientX: 12, clientY: 30, button: 0 });
    fireEvent.pointerUp(surface, { clientX: 12, clientY: 30, button: 0 });
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(commands("plugin:window|close")).toHaveLength(1));
    expect(commands("finish_region")).toHaveLength(0);
  });

  it("贴图锁定后停止拖拽和透明度调整，仍能关闭", async () => {
    const { surface, image, commands } = await windowFixture("pin-my-image");
    expect(image.src).toContain("my-image");
    fireEvent.wheel(surface, { deltaY: 100, altKey: true });
    expect(image.style.opacity).toBe("0.7");
    fireEvent.keyDown(window, { key: "l" });
    fireEvent.wheel(surface, { deltaY: 100, altKey: true });
    fireEvent.mouseDown(image, { button: 0 });
    expect(image.style.opacity).toBe("0.7");
    expect(commands("plugin:window|start_dragging")).toHaveLength(0);
    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    await waitFor(() => expect(commands("plugin:window|close")).toHaveLength(1));
  });
});
