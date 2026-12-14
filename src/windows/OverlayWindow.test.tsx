import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setupTauriMock, invokeArgs } from "../test/tauri";

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function pending() {
  let resolve!: () => void;
  const promise = new Promise<void>((done) => { resolve = done; });
  return { promise, resolve };
}

async function regionFixture(options: { show?: Promise<void>; load?: Promise<void>; text?: boolean } = {}) {
  const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
  const commands = (name: string) => calls.filter((call) => call.command === name);
  const frame = { id: 21, width: innerWidth * 2, height: innerHeight * 2, text: options.text ?? true };
  setupTauriMock((command, args) => {
    calls.push({ command, args: invokeArgs(args) });
    if (command === "current_region") return frame;
    if (command === "show_overlay") return options.show;
  }, { currentWindow: "region-picker", shouldMockEvents: true });
  vi.resetModules();
  vi.stubGlobal("PointerEvent", MouseEvent);
  vi.stubGlobal("ImageData", class {});
  vi.stubGlobal("fetch", vi.fn(async () => {
    await options.load;
    return { ok: true, arrayBuffer: async () => new ArrayBuffer(4) };
  }));
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ putImageData: vi.fn() } as unknown as CanvasRenderingContext2D);
  const { default: OverlayWindow } = await import("./OverlayWindow");
  const { container } = render(<OverlayWindow />);
  const surface = await screen.findByRole("main");
  surface.setPointerCapture = vi.fn();
  if (!options.load) await waitFor(() => expect(commands("show_overlay")).toHaveLength(1));
  return { container, surface, commands, frame };
}

async function windowFixture(
  label: string,
  size: { width: number; height: number } = { width: innerWidth * 2, height: innerHeight * 2 },
  position = { x: 0, y: 0 },
) {
  const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
  setupTauriMock((command, args) => {
    calls.push({ command, args: invokeArgs(args) });
    if (command === "platform_capabilities") return { textRecognition: { available: true } };
    if (command === "plugin:menu|new") return [45, "pin-menu"];
    if (command === "plugin:window|outer_position") return position;
    if (command === "plugin:window|current_monitor") {
      const area = { position: { x: 0, y: 0 }, size: { width: 2400, height: 1600 } };
      return { ...area, workArea: area, scaleFactor: 2 };
    }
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
    const { surface, commands } = await regionFixture();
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
      args: { id: 21, action: "capture", coords: [270 / innerWidth, 130 / innerHeight, 10.5 / innerWidth, 30 / innerHeight] },
    }]);
  });

  it.each([["p", "pin"], ["m", "markup"], ["t", "text"]])("adjusts the start, flips the size badge and routes %s once", async (key, action) => {
    const { surface, commands } = await regionFixture();
    fireEvent.pointerDown(surface, { button: 0, clientX: 20, clientY: 1 });
    fireEvent.pointerUp(surface, { button: 0, clientX: 120, clientY: 24, shiftKey: true });
    expect(screen.getByText("200 × 46").style.top).toBe("32px");
    expect(surface.querySelectorAll("[data-corner]")).toHaveLength(4);
    fireEvent.keyDown(window, { key: "ArrowRight", shiftKey: true, altKey: true });
    fireEvent.keyDown(window, { key: "ArrowDown", shiftKey: true });
    expect(screen.getByText("190 × 56")).toBeTruthy();
    fireEvent.keyDown(window, { key });
    fireEvent.keyDown(window, { key: "Enter" });
    expect(commands("finish_region").map((c) => c.args)).toEqual([{
      id: 21, action, coords: [25 / innerWidth, 1 / innerHeight, 120 / innerWidth, 29 / innerHeight],
    }]);
  });

  it("moves both corners while holding Space and does not offer unsupported OCR", async () => {
    const { surface, commands } = await regionFixture({ text: false });
    fireEvent.pointerDown(surface, { button: 0, clientX: 10, clientY: 20 });
    fireEvent.pointerMove(surface, { clientX: 110, clientY: 60 });
    fireEvent.keyDown(window, { key: " " });
    fireEvent.pointerMove(surface, { clientX: 130, clientY: 80 });
    fireEvent.keyUp(window, { key: " " });
    fireEvent.keyDown(window, { key: "t" });
    expect(commands("finish_region")).toEqual([]);
    fireEvent.keyDown(window, { key: "p" });
    expect(commands("finish_region")[0].args.coords).toEqual([30 / innerWidth, 40 / innerHeight, 130 / innerWidth, 80 / innerHeight]);
  });

  it("drops stale window events and clears the previous canvas on reuse", async () => {
    const { container, commands, frame } = await regionFixture();
    const { emit } = await import("@tauri-apps/api/event");
    const canvas = container.querySelector("canvas")!;
    await act(async () => emit("region-cleared", frame.id));
    expect(canvas.width).toBe(0);
    expect(container.querySelector("canvas")).toBeNull();
    await act(async () => emit("region-ready", { ...frame, id: 22 }));
    await act(async () => emit("region-ready", frame));
    await act(async () => emit("region-cleared", frame.id));
    expect(commands("show_overlay").map((c) => c.args.id)).toEqual([21, 22]);
    expect(container.querySelector("canvas")?.width).toBe(frame.width);
  });

  it("点击空区域和 Esc 取消不会生成截图", async () => {
    const { surface, commands } = await regionFixture();
    fireEvent.pointerDown(surface, { clientX: 12, clientY: 30, button: 0 });
    fireEvent.pointerUp(surface, { clientX: 12, clientY: 30, button: 0 });
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(commands("cancel_region")).toHaveLength(1));
    expect(commands("finish_region")).toHaveLength(0);
  });

  it("double click and 0 or 1 restore physical image pixels without starting a drag", async () => {
    vi.stubGlobal("devicePixelRatio", 2);
    const { image, commands } = await windowFixture("pin-hi", { width: 1224, height: 528 });
    fireEvent.mouseDown(image, { button: 0 });
    fireEvent.mouseUp(image);
    fireEvent.doubleClick(image);
    fireEvent.keyDown(window, { key: "1" });
    fireEvent.keyDown(window, { key: "0" });
    expect(commands("plugin:window|start_dragging")).toHaveLength(0);
    const sizes = commands("plugin:window|set_size");
    expect(sizes).toHaveLength(3);
    for (const { args } of sizes) expect(args.value).toMatchObject({ size: { width: 1224, height: 528 } });
    fireEvent.mouseDown(image, { button: 0, clientX: 1 });
    fireEvent.mouseMove(image, { buttons: 1, clientX: 6 });
    expect(commands("plugin:window|start_dragging")).toHaveLength(1);
  });

  it("悬停在右侧扩窗，原始像素大小和锁定后的窗口均不包含工具条", async () => {
    vi.stubGlobal("devicePixelRatio", 2);
    vi.stubGlobal("innerWidth", 400);
    vi.stubGlobal("innerHeight", 200);
    const { surface, image, commands } = await windowFixture("pin-hover", { width: 1200, height: 600 });
    const lastSize = () => commands("plugin:window|set_size").at(-1)?.args.value;
    fireEvent.mouseEnter(image);
    await waitFor(() => expect(surface.dataset.tools).toBe("right"));
    expect(surface.style.width).toBe("400px");
    expect(lastSize()).toMatchObject({ size: { width: 880, height: 400 } });
    fireEvent.doubleClick(image);
    expect(surface.style.width).toBe("600px");
    expect(lastSize()).toMatchObject({ size: { width: 1280, height: 600 } });
    fireEvent.click(screen.getByRole("button", { name: "锁定贴图" }));
    expect(commands("set_pin_locked")[0].args).toEqual({ locked: true });
    const { emit } = await import("@tauri-apps/api/event");
    await act(async () => emit("overlays-changed", { pinned: true, visible: true, locked: ["pin-hover"] }));
    expect(screen.queryByRole("button")).toBeNull();
    expect(lastSize()).toMatchObject({ size: { width: 1200, height: 600 } });
  });

  it.each([
    [400, 200, 1580, 400],
    [320, 24, 80, 320],
    [24, 16, 80, 66],
  ])("靠右或矮小的 %i × %i 贴图在下方展开，键盘离开后恢复原尺寸", async (width, height, x, expandedWidth) => {
    vi.stubGlobal("devicePixelRatio", 2);
    vi.stubGlobal("innerWidth", width);
    vi.stubGlobal("innerHeight", height);
    const { surface, commands } = await windowFixture("pin-edge", undefined, { x, y: 100 });
    const lastSize = () => commands("plugin:window|set_size").at(-1)?.args.value;
    await act(async () => screen.getByRole("button", { name: "锁定贴图" }).focus());
    expect(surface.dataset.tools).toBe("bottom");
    expect(lastSize()).toMatchObject({ size: { width: expandedWidth * 2, height: (height + 40) * 2 } });
    const close = screen.getByRole("button", { name: "关闭" });
    act(() => close.focus());
    expect(surface.dataset.tools).toBe("bottom");
    act(() => close.blur());
    expect(surface.dataset.tools).toBeUndefined();
    expect(lastSize()).toMatchObject({ size: { width: width * 2, height: height * 2 } });
  });

  it("鼠标快速掠过贴图时，迟到的屏幕位置不会重新展开工具条", async () => {
    const { surface, image, commands } = await windowFixture("pin-pass");
    await act(async () => {
      fireEvent.mouseEnter(image);
      fireEvent.mouseLeave(image);
    });
    expect(surface.dataset.tools).toBeUndefined();
    expect(commands("plugin:window|set_size")).toHaveLength(0);
  });

  it("右下角没有空间时保留完整贴图和系统菜单", async () => {
    vi.stubGlobal("devicePixelRatio", 2);
    vi.stubGlobal("innerWidth", 400);
    vi.stubGlobal("innerHeight", 200);
    const { surface, image, commands } = await windowFixture("pin-corner", undefined, { x: 1600, y: 1200 });
    await act(async () => fireEvent.mouseEnter(image));
    expect(surface.dataset.tools).toBeUndefined();
    expect(screen.queryByRole("button")).toBeNull();
    fireEvent.contextMenu(image);
    await waitFor(() => expect(commands("plugin:menu|popup")).toHaveLength(1));
    fireEvent.keyDown(window, { key: "l" });
    expect(commands("set_pin_locked")[0].args).toEqual({ locked: true });
    fireEvent.keyDown(window, { key: "Escape" });
    expect(commands("plugin:window|close")).toHaveLength(1);
  });

  it("uses a single native context menu even for a narrow pin and targets the current image", async () => {
    const { image, commands } = await windowFixture("pin-test-image", { width: 12, height: 400 });
    fireEvent.contextMenu(image, { clientX: 4, clientY: 180 });
    await waitFor(() => expect(commands("plugin:menu|popup")).toHaveLength(1));
    const options = commands("plugin:menu|new")[0].args.options as {
      items: Array<{ text?: string; enabled?: boolean; handler: { onmessage: () => void } }>;
    };
    expect(options.items.map((item) => item.text).filter(Boolean)).toEqual([
      "复制图片", "提取并复制文字", "标注", "原始像素大小", "锁定贴图", "关闭",
    ]);
    expect(options.items[1].enabled).toBe(true);
    for (const item of options.items.slice(0, 3)) item.handler.onmessage();
    for (const name of ["copy_snapshot", "copy_image_text", "annotate_snapshot"]) {
      expect(commands(name)[0].args.id).toBe("test-image");
    }
    fireEvent.keyDown(window, { key: "F10", shiftKey: true });
    await waitFor(() => expect(commands("plugin:menu|popup")).toHaveLength(2));
    expect(commands("plugin:menu|new")).toHaveLength(1);
  });

  it("独立的解锁按钮只解除当前贴图的锁定，失败时可重试", async () => {
    const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
    let fail = true;
    setupTauriMock((command, args) => {
      calls.push({ command, args: invokeArgs(args) });
      if (command === "set_pin_locked" && fail) throw new Error("无法解锁贴图");
    }, { currentWindow: "unlock-pin", shouldMockEvents: true });
    vi.resetModules();
    const { default: OverlayWindow } = await import("./OverlayWindow");
    render(<OverlayWindow />);
    const unlock = screen.getByRole("button", { name: "解锁这张贴图" });
    expect(screen.getAllByRole("button")).toHaveLength(1);
    expect(screen.queryByRole("img")).toBeNull();
    fireEvent.click(unlock);
    await waitFor(() => expect(calls.find((call) => call.command === "plugin:dialog|message")?.args.message).toContain("无法解锁贴图"));
    fail = false;
    fireEvent.click(unlock);
    expect(calls.filter(({ command }) => command === "set_pin_locked").map(({ args }) => args))
      .toEqual([{ locked: false }, { locked: false }]);
    expect(calls.some(({ command }) => command === "run_action" || command === "show_overlay")).toBe(false);
  });

  it("贴图锁定交给系统，穿透期间隐藏控件，外部解锁后恢复原透明度", async () => {
    const { surface, image, commands } = await windowFixture("pin-my-image");
    expect(image.src).toContain("my-image");
    fireEvent.wheel(surface, { deltaY: 100, altKey: true });
    expect(image.style.opacity).toBe("0.7");
    fireEvent.keyDown(window, { key: "l" });
    expect(commands("set_pin_locked")[0].args).toEqual({ locked: true });
    const { emit } = await import("@tauri-apps/api/event");
    await act(async () => emit("overlays-changed", { pinned: true, visible: true, locked: ["pin-my-image"] }));
    expect(image.style.opacity).toBe("0.55");
    expect(screen.queryByRole("button", { name: "关闭" })).toBeNull();
    fireEvent.wheel(surface, { deltaY: 100, altKey: true });
    fireEvent.mouseDown(image, { button: 0 });
    fireEvent.mouseMove(image, { buttons: 1, clientX: 14 });
    fireEvent.keyDown(window, { key: "1" });
    expect(commands("plugin:window|set_size")).toHaveLength(0);
    await act(async () => emit("overlays-changed", { pinned: true, visible: true, locked: ["pin-other"] }));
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
    const show = pending();
    const { commands } = await regionFixture({ show: show.promise });
    fireEvent.blur(window);
    expect(commands("cancel_region")).toHaveLength(0);
    await act(async () => show.resolve());
    fireEvent.blur(window);
    expect(commands("cancel_region")).toHaveLength(1);
  });

  it("区域选框在底图加载前忽略按下事件，指针取消后彻底复位不会粘连跟随", async () => {
    const load = pending();
    const { container, surface, commands } = await regionFixture({ load: load.promise });
    // 加载完成前按下并移动不会创建卡死的 0×0 选框
    fireEvent.pointerDown(surface, { button: 0, clientX: 20, clientY: 20, pointerId: 1 });
    fireEvent.pointerMove(surface, { clientX: 120, clientY: 120 });
    expect(container.querySelector(".region-outline")).toBeNull();

    await act(async () => load.resolve());

    fireEvent.pointerDown(surface, { button: 0, clientX: 20, clientY: 20, pointerId: 2 });
    fireEvent.pointerMove(surface, { clientX: 140, clientY: 100 });
    expect(container.querySelector(".region-outline")).toBeTruthy();

    // 系统手势或合成器中断触发 pointercancel 后选框清除，后续移动不再粘连
    fireEvent.pointerCancel(surface);
    expect(container.querySelector(".region-outline")).toBeNull();
    fireEvent.pointerMove(surface, { clientX: 240, clientY: 200 });
    expect(container.querySelector(".region-outline")).toBeNull();
    expect(commands("finish_region")).toHaveLength(0);
  });

  it("隐藏预加载窗口在 innerWidth=0 时挂载，显示映射后首次拖拽起点与选框不偏移", async () => {
    vi.stubGlobal("innerWidth", 0);
    vi.stubGlobal("innerHeight", 0);
    const frame = { id: 31, width: 1440, height: 900, text: true };
    const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
    setupTauriMock((command, args) => {
      calls.push({ command, args: invokeArgs(args) });
      if (command === "current_region") return frame;
    }, { currentWindow: "region-picker", shouldMockEvents: true });
    vi.resetModules();
    vi.stubGlobal("PointerEvent", MouseEvent);
    vi.stubGlobal("ImageData", class {});
    vi.stubGlobal("fetch", vi.fn(async () => ({ ok: true, arrayBuffer: async () => new ArrayBuffer(4) })));
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ putImageData: vi.fn() } as unknown as CanvasRenderingContext2D);
    const { default: OverlayWindow } = await import("./OverlayWindow");
    const { container } = render(<OverlayWindow />);
    const surface = await screen.findByRole("main");
    surface.setPointerCapture = vi.fn();
    await waitFor(() => expect(calls.some((c) => c.command === "show_overlay")).toBe(true));

    // WebKitGTK maps asynchronously after XMapWindow; even before resize fires, first pointerDown reads live 1440×900
    vi.stubGlobal("innerWidth", 1440);
    vi.stubGlobal("innerHeight", 900);
    fireEvent.pointerDown(surface, { button: 0, clientX: 140, clientY: 140, pointerId: 1 });
    fireEvent.pointerMove(surface, { clientX: 340, clientY: 260, pointerId: 1 });
    fireEvent.pointerUp(surface, { button: 0, clientX: 340, clientY: 260, shiftKey: true, pointerId: 1 });

    expect(screen.getByText("200 × 120")).toBeTruthy();
    const outline = container.querySelector(".region-outline") as HTMLElement;
    expect({
      left: outline.style.left,
      top: outline.style.top,
      width: outline.style.width,
      height: outline.style.height,
    }).toEqual({ left: "140px", top: "140px", width: "200px", height: "120px" });
  });
});
