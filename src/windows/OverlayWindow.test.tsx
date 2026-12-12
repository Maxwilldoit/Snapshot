import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setupTauriMock, invokeArgs } from "../test/tauri";

afterEach(() => {
  vi.unstubAllGlobals();
});

async function windowFixture(
  label: string,
  size: { width: number; height: number } = { width: innerWidth * 2, height: innerHeight * 2 },
) {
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
    naturalWidth: { value: size.width },
    naturalHeight: { value: size.height },
  });
  fireEvent.load(image);
  return { surface, image, commands: (name: string) => calls.filter((call) => call.command === name) };
}

async function pinWheel(width: number, height: number, scale = 1) {
  vi.stubGlobal("innerWidth", width);
  vi.stubGlobal("innerHeight", height);
  vi.stubGlobal("devicePixelRatio", scale);
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
    cb(0);
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", vi.fn());
  const { surface, commands } = await windowFixture("pin-image", { width, height });
  return (deltaY: number) => {
    fireEvent.wheel(surface, { deltaY });
    const value = commands("plugin:window|set_size").at(-1)?.args.value as
      | { size: { width: number; height: number } }
      | undefined;
    const size = value?.size ?? { width: width * scale, height: height * scale };
    return { width: size.width, height: size.height };
  };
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

  it("竖长贴图放大到高度上限后反向滚轮立即缩小，不会出现空转死区", async () => {
    const wheel = await pinWheel(400, 1600);
    wheel(-5000);
    expect(wheel(-5000)).toEqual({ width: 1024, height: 4096 });
    const shrunk = wheel(100);
    expect(shrunk.width).toBeLessThan(1024);
    expect(shrunk.height).toBeLessThan(4096);
  });

  it.each([
    [800, 40, 1, 655, 33],
    [512, 8, 2, 838, 13],
    [8, 512, 2, 13, 838],
  ])("窄条贴图 %i × %i，像素比 %i，缩小时不会反向放大", async (w, h, dpr, width, height) => {
    const wheel = await pinWheel(w, h, dpr);
    expect(wheel(100)).toEqual({ width, height });
    expect(wheel(-100)).toEqual({ width: w * dpr, height: h * dpr });
  });

  it("超宽贴图在上下限都能立即反向缩放", async () => {
    const wheel = await pinWheel(1024, 16);
    expect(wheel(-5000)).toEqual({ width: 4096, height: 64 });
    expect(wheel(100).width).toBeLessThan(4096);
    expect(wheel(5000)).toEqual({ width: 72, height: 1 });
    expect(wheel(-100).width).toBeGreaterThan(72);
  });

  it("小于常规下限的贴图仍能回到初始尺寸", async () => {
    const wheel = await pinWheel(32, 16);
    expect(wheel(100)).toEqual({ width: 32, height: 16 });
    expect(wheel(-100).width).toBeGreaterThan(32);
    expect(wheel(5000)).toEqual({ width: 32, height: 16 });
  });

  it("跨不同像素密度显示器拖动后，滚轮按新屏幕物理尺寸平滑衔接，且加载前滚轮不污染比例", async () => {
    vi.stubGlobal("innerWidth", 400);
    vi.stubGlobal("innerHeight", 200);
    vi.stubGlobal("devicePixelRatio", 2);
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
      cb(0);
      return 1;
    });
    vi.stubGlobal("cancelAnimationFrame", vi.fn());
    const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
    setupTauriMock((command, args) => {
      calls.push({ command, args: invokeArgs(args) });
    }, { currentWindow: "pin-cross-dpi", shouldMockEvents: true });
    vi.resetModules();
    const { default: OverlayWindow } = await import("./OverlayWindow");
    const { container } = render(<OverlayWindow />);
    const surface = screen.getByRole("main");
    const image = container.querySelector("img")!;

    // 图片加载完成前滚轮不发起缩放，也不按默认比例锁定正方形
    fireEvent.wheel(surface, { deltaY: -200 });
    expect(calls.filter((c) => c.command === "plugin:window|set_size")).toHaveLength(0);

    Object.defineProperties(image, {
      naturalWidth: { value: 800 },
      naturalHeight: { value: 400 },
    });
    fireEvent.load(image);
    fireEvent.wheel(surface, { deltaY: 0 });

    // 先在 2x 屏微调一次（物理 800×400 -> 略放大），再移到 1x 副屏（系统保持逻辑尺寸，物理减半）
    fireEvent.wheel(surface, { deltaY: -100 });
    const onRetina = (calls.filter((c) => c.command === "plugin:window|set_size").at(-1)!.args.value as {
      size: { width: number; height: number };
    }).size;
    expect(onRetina.width).toBeGreaterThan(800);
    expect(Math.round(onRetina.width / onRetina.height)).toBe(2);

    vi.stubGlobal("devicePixelRatio", 1);
    fireEvent.wheel(surface, { deltaY: 100 });
    const onStandard = (calls.filter((c) => c.command === "plugin:window|set_size").at(-1)!.args.value as {
      size: { width: number; height: number };
    }).size;
    // 回到初始逻辑尺寸 400×200（1x 物理像素），不会跳成 800×400
    expect({ width: onStandard.width, height: onStandard.height }).toEqual({ width: 400, height: 200 });
  });

  it("区域选框在 show_overlay 完成前忽略隐藏窗口失焦，展示后失焦正常取消", async () => {
    let finishShow!: () => void;
    const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
    setupTauriMock((command, args) => {
      calls.push({ command, args: invokeArgs(args) });
      if (command === "show_overlay") {
        return new Promise<void>((resolve) => {
          finishShow = resolve;
        });
      }
    }, { currentWindow: "region-99", shouldMockEvents: true });
    vi.resetModules();
    const { default: OverlayWindow } = await import("./OverlayWindow");
    const { container } = render(<OverlayWindow />);
    const image = container.querySelector("img")!;
    Object.defineProperties(image, {
      naturalWidth: { value: 1600 },
      naturalHeight: { value: 900 },
    });
    fireEvent.load(image);
    fireEvent.blur(window);
    expect(calls.filter((c) => c.command === "plugin:window|close")).toHaveLength(0);

    finishShow();
    await waitFor(() => {
      fireEvent.blur(window);
      expect(calls.filter((c) => c.command === "plugin:window|close").length).toBeGreaterThan(0);
    });
  });

  it("区域选框在底图加载前忽略按下事件，指针取消后彻底复位不会粘连跟随", async () => {
    const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
    setupTauriMock((command, args) => {
      calls.push({ command, args: invokeArgs(args) });
    }, { currentWindow: "region-100", shouldMockEvents: true });
    vi.resetModules();
    const { default: OverlayWindow } = await import("./OverlayWindow");
    const { container } = render(<OverlayWindow />);
    const surface = screen.getByRole("main");
    surface.setPointerCapture = vi.fn();

    // 加载完成前按下并移动不会创建卡死的 0×0 选框
    fireEvent.pointerDown(surface, { button: 0, clientX: 20, clientY: 20, pointerId: 1 });
    fireEvent.pointerMove(surface, { clientX: 120, clientY: 120 });
    expect(container.querySelector(".region-outline")).toBeNull();

    const image = container.querySelector("img")!;
    Object.defineProperties(image, {
      naturalWidth: { value: 1600 },
      naturalHeight: { value: 900 },
    });
    fireEvent.load(image);

    fireEvent.pointerDown(surface, { button: 0, clientX: 20, clientY: 20, pointerId: 2 });
    fireEvent.pointerMove(surface, { clientX: 140, clientY: 100 });
    expect(container.querySelector(".region-outline")).toBeTruthy();

    // 系统手势或合成器中断触发 pointercancel 后选框清除，后续移动不再粘连
    fireEvent.pointerCancel(surface);
    expect(container.querySelector(".region-outline")).toBeNull();
    fireEvent.pointerMove(surface, { clientX: 240, clientY: 200 });
    expect(container.querySelector(".region-outline")).toBeNull();
    expect(calls.filter((c) => c.command === "finish_region")).toHaveLength(0);
  });
});
