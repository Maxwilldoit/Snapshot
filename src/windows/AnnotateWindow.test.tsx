import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { emit } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AnnotateWindow } from "./AnnotateWindow";
import { setupTauriMock, invokeArgs, type IPCHandler } from "../test/tauri";

vi.mock("@tauri-apps/api/core", { spy: true });

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
});

/** 原图 200×100，显示成 100×50：屏幕上 1px = 原图 2px */
async function editor(copyError: string | null = null, handleSession?: IPCHandler) {
  const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
  let image = "data:image/png;base64,original";
  setupTauriMock((command, payload) => {
    calls.push({ command, args: invokeArgs(payload) });
    if (handleSession && (command === "get_annotate_session" || command === "annotate_snapshot")) {
      return handleSession(command, payload);
    }
    if (command === "get_annotate_session") return image ? { id: 1, imageData: image, title: "历史截图" } : null;
    if (command === "commit_markup") return copyError;
  }, { currentWindow: "annotate", shouldMockEvents: true });
  vi.stubGlobal("Image", class {
    naturalWidth = 200;
    naturalHeight = 100;
    onload?: () => void;
    crossOrigin = "";
    set src(_value: string) {
      expect(this.crossOrigin).toBe("anonymous");
      queueMicrotask(() => this.onload?.());
    }
  });
  vi.stubGlobal("PointerEvent", MouseEvent);
  // 逐帧绘制在测试里同步执行；减弱动效，免得动画帧一直排下去
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => { callback(performance.now()); return 0; });
  vi.stubGlobal("cancelAnimationFrame", () => {});
  vi.stubGlobal("matchMedia", (query: string) => ({ matches: query.includes("reduce"), media: query, addEventListener() {}, removeEventListener() {} }));
  const strokeStyles: string[] = [];
  const fillStyles: string[] = [];
  const lineWidths: number[] = [];
  const compositeOps: string[] = [];
  // 每块「像素」用坐标编码，马赛克后应变成同一个值
  const getImageData = vi.fn((x: number, y: number, w: number, h: number) => {
    const data = new Uint8ClampedArray(w * h * 4);
    for (let row = 0; row < h; row += 1) for (let col = 0; col < w; col += 1) {
      const index = (row * w + col) * 4;
      data[index] = (col * 37 + row * 11) % 256;
      data[index + 1] = (col * 5) % 256;
      data[index + 2] = (row * 9) % 256;
      data[index + 3] = 255;
    }
    return { data, width: w, height: h, x, y };
  });
  let currentComposite = "source-over";
  const context = {
    setTransform: vi.fn(), translate: vi.fn(), clearRect: vi.fn(), drawImage: vi.fn(), save: vi.fn(), restore: vi.fn(),
    getImageData, putImageData: vi.fn(),
    beginPath: vi.fn(), moveTo: vi.fn(), lineTo: vi.fn(), quadraticCurveTo: vi.fn(), closePath: vi.fn(),
    stroke: vi.fn(), fill: vi.fn(), strokeRect: vi.fn(), arc: vi.fn(), setLineDash: vi.fn(), fillRect: vi.fn(),
    set lineWidth(value: number) { lineWidths.push(value); },
    get lineWidth() { return lineWidths.at(-1) ?? 1; },
    lineCap: "butt", lineJoin: "miter",
    globalAlpha: 1,
    set globalCompositeOperation(value: string) { currentComposite = value; compositeOps.push(value); },
    get globalCompositeOperation() { return currentComposite; },
    set strokeStyle(value: string) { strokeStyles.push(value); },
    get strokeStyle() { return strokeStyles.at(-1) ?? ""; },
    set fillStyle(value: string) { fillStyles.push(value); },
    get fillStyle() { return fillStyles.at(-1) ?? ""; },
  };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context as unknown as CanvasRenderingContext2D);
  vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation((cb) => cb(new Blob([new Uint8Array([1,2,3])])));
  render(<AnnotateWindow />);
  await waitFor(() => expect(button("画笔").disabled).toBe(false));
  const canvas = screen.getByLabelText("截图标注画布") as HTMLCanvasElement;
  canvas.setPointerCapture = vi.fn();
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({ left: 0, top: 0, width: 100, height: 50 } as DOMRect);
  /** 屏幕坐标画一笔 */
  const drag = (from: [number, number], to: [number, number], init: MouseEventInit = {}) => {
    fireEvent.pointerDown(canvas, { button: 0, clientX: from[0], clientY: from[1], ...init });
    fireEvent.pointerMove(canvas, { clientX: (from[0] + to[0]) / 2, clientY: (from[1] + to[1]) / 2, ...init });
    fireEvent.pointerMove(canvas, { clientX: to[0], clientY: to[1], ...init });
    fireEvent.pointerUp(canvas);
  };
  const click = (x: number, y: number) => {
    fireEvent.pointerDown(canvas, { button: 0, clientX: x, clientY: y });
    fireEvent.pointerUp(canvas);
  };
  /** 裁剪后画布只显示剩下的部分：等显示尺寸落定（逻辑像素 1:1），再按实际显示大小重设坐标换算 */
  const refit = async (expectedWidth: number) => {
    await waitFor(() => expect(canvas.style.width).toBe(`${expectedWidth}px`));
    const rect = () => {
      const width = parseFloat(canvas.style.width) || 100;
      const height = parseFloat(canvas.style.height) || 50;
      return { left: 0, top: 0, width, height } as DOMRect;
    };
    vi.spyOn(canvas, "getBoundingClientRect").mockImplementation(rect);
  };
  return { calls, context, canvas, drag, click, refit, strokeStyles, lineWidths, compositeOps, setImage: (value: string) => { image = value; } };
}

const button = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;
const key = (init: KeyboardEventInit) => fireEvent.keyDown(window, init);
const pressed = (name: string) => button(name).getAttribute("aria-pressed") === "true";

describe("截图标注：精简工具栏与独立笔刷", () => {
  it.each(["实色遮盖", "马赛克"])("%s 的主操作保存并复制，撤销最后一块后恢复普通保存", async (style) => {
    const { drag } = await editor();
    const ipc = vi.mocked(invoke).mockClear();
    key({ key: "m" });
    fireEvent.click(screen.getByRole("radio", { name: style }));
    drag([12, 8], [58, 34]);
    expect(button("保存并复制")).toBeTruthy();
    key({ key: "z", ctrlKey: true });
    expect(button("保存")).toBeTruthy();
    key({ key: "z", ctrlKey: true, shiftKey: true });
    fireEvent.click(button("保存并复制"));
    expect(await screen.findByText("已保存并复制")).toBeTruthy();
    expect(ipc).toHaveBeenCalledWith("commit_markup", expect.any(Uint8Array),
      { headers: { "x-session": "1", "x-action": "both" } });
  });

  it.each([["仅保存", "save"], ["保存并复制", "both"]])("打码后保存快捷键明确询问剪贴板操作，支持取消和%s", async (label, action) => {
    const { drag, calls } = await editor();
    const ipc = vi.mocked(invoke).mockClear();
    key({ key: "m" });
    drag([5, 7], [25, 22]);
    key({ key: "s", ctrlKey: true });
    expect(screen.getByRole("alertdialog").textContent).toContain("原图");
    key({ key: "Escape" });
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(calls.some((c) => c.command === "commit_markup")).toBe(false);
    key({ key: "s", ctrlKey: true });
    const dialog = screen.getByRole("alertdialog");
    fireEvent.click(within(dialog).getByRole("button", { name: label }));
    await waitFor(() => expect(ipc).toHaveBeenCalledWith("commit_markup", expect.any(Uint8Array),
      { headers: { "x-session": "1", "x-action": action } }));
    expect(calls.filter((c) => c.command === "commit_markup")).toHaveLength(1);
  });

  it.each([false, true])("仅保存与普通保存快捷键不触碰剪贴板，打码 = %s", async (mask) => {
    const { drag } = await editor();
    const ipc = vi.mocked(invoke).mockClear();
    if (mask) key({ key: "m" });
    drag([5, 7], [25, 22]);
    if (mask) fireEvent.click(button("仅保存"));
    else key({ key: "s", ctrlKey: true });
    await waitFor(() => expect(ipc).toHaveBeenCalledWith("commit_markup", expect.any(Uint8Array),
      { headers: { "x-session": "1", "x-action": "save" } }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    if (mask) expect(screen.getByText("已保存，剪贴板未更新")).toBeTruthy();
  });

  it("打码保存完成而复制出错时，重试复制不再次导出和替换历史图片", async () => {
    const { drag, calls } = await editor("剪贴板忙");
    key({ key: "m" });
    drag([2, 5], [40, 32]);
    key({ key: "Enter", ctrlKey: true });
    expect(await screen.findByText(/已保存，复制未完成/)).toBeTruthy();
    key({ key: "c", ctrlKey: true });
    await waitFor(() => expect(calls.filter((call) => call.command === "commit_markup")
      .map((call) => call.args)).toEqual([new Uint8Array([1, 2, 3]), new Uint8Array()]));
    expect(calls.some((call) => call.command === "annotate_close")).toBe(false);
  });

  it("切换截图与关闭都保护未保存内容，确认后只切换一次", async () => {
    const { drag, calls } = await editor();
    drag([2, 5], [40, 32]);
    key({ key: "w", ctrlKey: true });
    expect(await screen.findByText("放弃未保存的标注？")).toBeTruthy();
    fireEvent.click(button("取消"));
    expect(calls.some((call) => call.command === "annotate_close")).toBe(false);
    await act(async () => { await emit("markup-request", "second"); });
    expect(await screen.findByText("放弃未保存的标注？")).toBeTruthy();
    fireEvent.click(button("放弃标注"));
    await waitFor(() => expect(calls.filter((call) => call.command === "annotate_snapshot")).toEqual([
      { command: "annotate_snapshot", args: { id: "second", replacing: 1 } },
    ]));
  });

  it("只保留选择、画笔、荧光笔、马赛克、裁剪 5 项工具，默认画笔，数字键 1–5 与字母切换", async () => {
    const { context, drag, strokeStyles } = await editor();
    const order = ["选择", "画笔", "荧光笔", "马赛克", "裁剪"];
    const shown = Array.from(screen.getByRole("group", { name: "标注工具" }).querySelectorAll("button")).map((item) => item.getAttribute("aria-label"));
    expect(shown).toEqual(order);
    for (const removed of ["箭头", "矩形", "椭圆", "文字", "编号"]) {
      expect(screen.queryByRole("button", { name: removed })).toBeNull();
    }

    // 默认画笔（黑色），开窗不自动遮挡画面
    expect(pressed("画笔")).toBe(true);
    expect(screen.queryByRole("dialog", { name: "颜色和粗细" })).toBeNull();
    strokeStyles.length = 0;
    drag([10, 5], [30, 20]);
    expect(context.moveTo).toHaveBeenCalledWith(20, 10);
    expect(strokeStyles).toContain("#1d1d1f");

    order.forEach((label, index) => {
      key({ key: String(index + 1), code: `Digit${index + 1}` });
      expect(pressed(label)).toBe(true);
    });
    for (const [letter, label] of [["v", "选择"], ["p", "画笔"], ["h", "荧光笔"], ["m", "马赛克"], ["c", "裁剪"]]) {
      key({ key: letter });
      expect(pressed(label)).toBe(true);
    }
    key({ key: "4", code: "Numpad4" });
    expect(pressed("马赛克")).toBe(true);
    expect(button("选择").title).toBe("选择  1 / V");
    expect(button("画笔").title).toBe("画笔  2 / P");
    expect(button("荧光笔").title).toBe("荧光笔  3 / H");
    expect(button("马赛克").title).toBe("马赛克  4 / M");
    expect(button("裁剪").title).toBe("裁剪  5 / C");
  });

  it("工具栏选中态不渲染胶囊底色滑块，也不铺背景阴影", async () => {
    const styles = (await import("../styles/annotate.css?raw")).default;
    await editor();
    render(<style>{styles}</style>);
    const group = screen.getByRole("group", { name: "标注工具" });
    expect(group.querySelector(".annotate-pill")).toBeNull();

    const active = button("画笔");
    expect(active.className).toContain("is-on");
    expect(getComputedStyle(active).backgroundColor).toBe("rgba(0, 0, 0, 0)");
    expect(getComputedStyle(active).boxShadow).toBe("none");

    fireEvent.click(button("马赛克"));
    expect(group.querySelector(".annotate-pill")).toBeNull();
    expect(getComputedStyle(button("马赛克")).backgroundColor).toBe("rgba(0, 0, 0, 0)");
    expect(getComputedStyle(button("马赛克")).boxShadow).toBe("none");
  });

  it("画笔默认黑色、荧光笔默认黄色，两者各自独立记忆颜色与粗细并持久化", async () => {
    const { drag, strokeStyles, lineWidths, compositeOps } = await editor();

    // 画笔默认黑色、粗细 4
    fireEvent.click(button("画笔"));
    expect(screen.getByRole("radio", { name: "黑色" }).getAttribute("aria-checked")).toBe("true");
    expect((screen.getByRole("slider", { name: "粗细" }) as HTMLInputElement).value).toBe("4");
    // 色板中不再混入马赛克
    expect(screen.queryByRole("radio", { name: "马赛克" })).toBeNull();

    // 切到荧光笔：默认黄色、粗细 4，不受画笔黑色影响
    fireEvent.click(button("荧光笔"));
    expect(screen.getByRole("radio", { name: "黄色" }).getAttribute("aria-checked")).toBe("true");
    expect((screen.getByRole("slider", { name: "粗细" }) as HTMLInputElement).value).toBe("4");

    // 把荧光笔改成绿色、粗细 9
    fireEvent.click(screen.getByRole("radio", { name: "绿色" }));
    fireEvent.change(screen.getByRole("slider", { name: "粗细" }), { target: { value: "9" } });
    fireEvent.pointerUp(screen.getByRole("slider", { name: "粗细" }));
    strokeStyles.length = 0;
    lineWidths.length = 0;
    compositeOps.length = 0;
    drag([10, 10], [40, 10]);
    expect(strokeStyles).toContain("#34c759");
    expect(lineWidths).toContain(40); // highlightWidth(9, 1) = 9*4 + 4 = 40
    expect(compositeOps).toContain("multiply");

    // 切回画笔：画笔仍是黑色、粗细 4，完全没被荧光笔带偏
    key({ key: "p" });
    expect(screen.getByRole("radio", { name: "黑色" }).getAttribute("aria-checked")).toBe("true");
    expect((screen.getByRole("slider", { name: "粗细" }) as HTMLInputElement).value).toBe("4");
    fireEvent.click(screen.getByRole("radio", { name: "蓝色" }));
    fireEvent.change(screen.getByRole("slider", { name: "粗细" }), { target: { value: "7" } });
    fireEvent.pointerUp(screen.getByRole("slider", { name: "粗细" }));
    strokeStyles.length = 0;
    lineWidths.length = 0;
    drag([10, 25], [40, 25]);
    expect(strokeStyles.at(-1)).toBe("#007aff");
    expect(lineWidths.at(-1)).toBe(7);

    // 重新打开窗口：两支笔各自记住自己的颜色和粗细
    cleanup();
    await editor();
    key({ key: "p" });
    expect(screen.getByRole("radio", { name: "蓝色" }).getAttribute("aria-checked")).toBe("true");
    expect((screen.getByRole("slider", { name: "粗细" }) as HTMLInputElement).value).toBe("7");
    key({ key: "h" });
    expect(screen.getByRole("radio", { name: "绿色" }).getAttribute("aria-checked")).toBe("true");
    expect((screen.getByRole("slider", { name: "粗细" }) as HTMLInputElement).value).toBe("9");
  });

  it("颜色/粗细弹层只被画笔、荧光笔和马赛克唤起；打码样式不带色板", async () => {
    const { canvas } = await editor();
    const brushPop = () => screen.queryByRole("dialog", { name: "颜色和粗细" });
    const mosaicPop = () => screen.queryByRole("dialog", { name: "打码样式" });
    expect(brushPop()).toBeNull();
    expect(mosaicPop()).toBeNull();
    for (const letter of ["v", "c"]) {
      key({ key: letter });
      expect(brushPop()).toBeNull();
      expect(mosaicPop()).toBeNull();
    }
    key({ key: "p" });
    expect(brushPop()).toBeTruthy();
    // 鼠标再点一次当前激活的画笔即可收起弹层，再点重开
    fireEvent.click(button("画笔"));
    expect(brushPop()).toBeNull();
    fireEvent.click(button("画笔"));
    expect(brushPop()).toBeTruthy();
    // 画笔 ↔ 荧光笔互切保持打开
    key({ key: "h" });
    expect(brushPop()).toBeTruthy();
    // 切到马赛克：可切换样式和调整粗细，不含颜色单选组
    key({ key: "m" });
    expect(brushPop()).toBeNull();
    expect(mosaicPop()).toBeTruthy();
    expect(screen.queryByRole("radiogroup", { name: "颜色" })).toBeNull();
    expect(screen.getByRole("slider", { name: "粗细" })).toBeTruthy();
    // Esc 收起
    key({ key: "Escape" });
    expect(mosaicPop()).toBeNull();
    // 点画布开始画自动收起
    fireEvent.click(button("荧光笔"));
    expect(brushPop()).toBeTruthy();
    fireEvent.pointerDown(canvas, { button: 0, clientX: 10, clientY: 10 });
    fireEvent.pointerUp(canvas);
    expect(brushPop()).toBeNull();
  });

  it("实色遮盖向外取整，导出时直接覆盖，选中后可切回马赛克再撤销", async () => {
    const { context, drag, click, calls } = await editor();
    key({ key: "m" });
    fireEvent.click(screen.getByRole("radio", { name: "实色遮盖" }));
    expect(screen.queryByRole("slider")).toBeNull();
    drag([31.5, 23.25], [5.75, 6.5]);
    const copy = async () => {
      const count = calls.length;
      context.fillRect.mockClear();
      context.getImageData.mockClear();
      key({ key: "c", ctrlKey: true });
      await waitFor(() => expect(calls.slice(count).some((call) => call.command === "commit_markup")).toBe(true));
    };
    await copy();
    expect(context.fillRect).toHaveBeenCalledWith(11, 13, 52, 34);
    expect(context.getImageData).not.toHaveBeenCalled();
    click(14, 13);
    key({ key: "m" });
    fireEvent.click(screen.getByRole("radio", { name: "马赛克" }));
    await copy();
    expect(context.getImageData).toHaveBeenCalled();
    key({ key: "z", ctrlKey: true });
    await copy();
    expect(context.fillRect).toHaveBeenCalledWith(11, 13, 52, 34);
  });

  it("马赛克是顶栏独立像素格图标工具（⇧ 正方形），独立记忆颗粒粗细并支持四角缩放与撤销", async () => {
    const { context, drag, click, calls } = await editor();
    expect(button("马赛克").querySelectorAll("rect").length).toBeGreaterThanOrEqual(16);
    key({ key: "m" });
    expect(pressed("马赛克")).toBe(true);
    // 把马赛克粗细调到 8（mosaicBlock(8, 1) = 18px 一块），不影响画笔粗细 4
    const slider = screen.getByRole("slider", { name: "粗细" }) as HTMLInputElement;
    expect(slider.value).toBe("4");
    fireEvent.change(slider, { target: { value: "8" } });
    fireEvent.pointerUp(slider);
    drag([10, 5], [30, 20]);
    const lastPut = () => context.putImageData.mock.calls.at(-1)!;
    const [region, x, y] = lastPut();
    expect([x, y, region.width, region.height]).toEqual([20, 10, 40, 30]);
    const pixel = (px: number, py: number) => Array.from(region.data.slice((py * region.width + px) * 4, (py * region.width + px) * 4 + 4));
    expect(pixel(0, 0)).toEqual(pixel(17, 17));
    expect(pixel(0, 0)).not.toEqual(pixel(18, 0));

    // 画笔自己的粗细仍是 4，没被马赛克的 8 影响
    key({ key: "p" });
    expect((screen.getByRole("slider", { name: "粗细" }) as HTMLInputElement).value).toBe("4");
    key({ key: "Escape" });

    // 点中马赛克块后拖右下角放大，⇧ 约束正方形
    key({ key: "m" });
    key({ key: "Escape" });
    click(20, 12);
    drag([30, 20], [40, 22], { shiftKey: true });
    const [, sx, sy] = lastPut();
    expect([sx, sy, lastPut()[0].width, lastPut()[0].height]).toEqual([20, 10, 60, 60]);

    const before = context.putImageData.mock.calls.length;
    fireEvent.click(button("保存并复制"));
    await waitFor(() => expect(calls).toContainEqual({
      command: "commit_markup", args: new Uint8Array([1, 2, 3]),
    }));
    const exported = context.putImageData.mock.calls.slice(before);
    expect(exported.map((call) => [call[1], call[2], call[0].width, call[0].height])).toContainEqual([20, 10, 60, 60]);

    // 重新打开窗口：马赛克自己的粗细 8 仍然保留
    cleanup();
    await editor();
    key({ key: "m" });
    expect((screen.getByRole("slider", { name: "粗细" }) as HTMLInputElement).value).toBe("8");
  });

  it("点选画笔笔迹可单独改色/改粗细并撤销；切到荧光笔不会误改画笔笔迹", async () => {
    const { drag, click, strokeStyles, lineWidths } = await editor();
    drag([10, 10], [40, 10]); // 画一笔默认黑色画笔
    click(25, 10); // 选中这笔
    key({ key: "p" });
    fireEvent.click(screen.getByRole("radio", { name: "红色" }));
    expect(strokeStyles).toContain("#ff3b30");

    // 切到荧光笔并改色：刚才选中的画笔笔迹已取消选中，不会被改成黄色或绿色
    key({ key: "h" });
    strokeStyles.length = 0;
    fireEvent.click(screen.getByRole("radio", { name: "绿色" }));
    expect(strokeStyles).not.toContain("#34c759");

    // 撤销刚才画笔笔迹的改色：回到黑色
    key({ key: "Escape" }); // 先收起弹层
    lineWidths.length = 0;
    strokeStyles.length = 0;
    fireEvent.click(button("撤销"));
    expect(strokeStyles).toContain("#1d1d1f");
  });
});

describe("截图标注：对象编辑与裁剪出口", () => {
  it("选择工具悬停有细框，移开或换工具就消失；点中拖动、Delete 删除均可撤销", async () => {
    const { drag, click, canvas, context, strokeStyles } = await editor();
    drag([10, 10], [40, 10]);
    strokeStyles.length = 0;
    fireEvent.pointerMove(canvas, { clientX: 25, clientY: 10 });
    expect(strokeStyles).not.toContain("rgba(0, 122, 255, 0.55)");
    expect(canvas.style.cursor).toBe("crosshair");

    key({ key: "v" });
    strokeStyles.length = 0;
    fireEvent.pointerMove(canvas, { clientX: 25, clientY: 10 });
    expect(strokeStyles).toContain("rgba(0, 122, 255, 0.55)");
    expect(canvas.style.cursor).toBe("move");

    strokeStyles.length = 0;
    fireEvent.pointerLeave(canvas);
    expect(strokeStyles).not.toContain("rgba(0, 122, 255, 0.55)");

    click(25, 10);
    context.moveTo.mockClear();
    key({ key: "Delete" });
    expect(context.moveTo).not.toHaveBeenCalledWith(20, 20);
    fireEvent.click(button("撤销"));
    expect(context.moveTo).toHaveBeenCalledWith(20, 20);
    expect(button("重做").disabled).toBe(false);
  });

  it("误点、拖到一半按 Esc 都不留下对象，也不会关窗", async () => {
    const { drag, canvas, calls } = await editor();
    drag([10, 5], [11, 6]);
    expect(button("撤销").disabled).toBe(true);
    key({ key: "m" });
    drag([10, 5], [40, 6]);
    expect(button("撤销").disabled).toBe(true);
    fireEvent.pointerDown(canvas, { button: 0, clientX: 10, clientY: 5 });
    fireEvent.pointerMove(canvas, { clientX: 40, clientY: 30 });
    key({ key: "Escape" });
    fireEvent.pointerUp(canvas);
    expect(button("撤销").disabled).toBe(true);
    expect(calls.some((call) => call.command === "annotate_close")).toBe(false);
    expect(fireEvent.contextMenu(canvas)).toBe(false);
  });

  it("连续裁剪后画笔与马赛克坐标均不漂移，支持撤销、重做和键盘微调", async () => {
    const { canvas, context, drag, refit, calls } = await editor();
    key({ key: "m" });
    drag([20, 10], [40, 25]); // 原图 (40,20)–(80,50)
    fireEvent.click(button("裁剪"));
    expect(document.activeElement).toBe(canvas);
    drag([15, 8], [65, 38]); // 取景框 (30,16) 100×60
    expect([canvas.width, canvas.height]).toEqual([100, 60]);
    await refit(100);

    // 裁剪后马赛克按取景框换算回画布坐标读写
    context.getImageData.mockClear();
    context.putImageData.mockClear();
    fireEvent.click(button("撤销"));
    fireEvent.click(button("重做"));
    expect(context.getImageData.mock.calls).toContainEqual([10, 4, 40, 30]);
    expect(context.putImageData.mock.calls.some((call) => call[1] === 10 && call[2] === 4)).toBe(true);

    // 裁剪后用画笔继续画：屏幕 (20,20) → 原图 (50,36)
    await refit(100);
    key({ key: "p" });
    key({ key: "Escape" });
    drag([20, 20], [60, 40]);
    expect(context.moveTo).toHaveBeenCalledWith(50, 36);

    // 切回裁剪做方向键微调并导出
    fireEvent.click(button("裁剪"));
    fireEvent.keyDown(canvas, { key: "ArrowRight", shiftKey: true });
    expect([canvas.width, canvas.height]).toEqual([99, 60]);
    fireEvent.click(button("保存并复制"));
    await waitFor(() => expect(calls).toContainEqual({
      command: "commit_markup", args: new Uint8Array([1, 2, 3]),
    }));
  });

  it("copies without closing and protects a dirty session on native close and replacement", async () => {
    const { drag, calls } = await editor();
    key({ key: "c", ctrlKey: true, metaKey: true });
    await waitFor(() => expect(calls.some((c) => c.command === "commit_markup")).toBe(true));
    expect(calls.some((c) => c.command === "annotate_close")).toBe(false);
    drag([10, 5], [30, 20]);
    await act(async () => { await emit("markup-request", "another"); });
    expect(await screen.findByRole("alertdialog")).toBeTruthy();
    fireEvent.click(button("取消"));
    key({ key: "w", ctrlKey: true, metaKey: true });
    expect(await screen.findByRole("alertdialog")).toBeTruthy();
    expect(calls.some((c) => c.command === "annotate_close" || c.command === "annotate_snapshot")).toBe(false);
  });

  it("⌘S 或「保存」存入历史；Esc 有改动时需二次确认；无图片时禁止导出", async () => {
    const { drag, setImage, calls } = await editor();
    const count = (command: string) => calls.filter((call) => call.command === command).length;
    drag([10, 5], [30, 20]);
    key({ key: "Escape" });
    expect(await screen.findByText("再按一次 Esc 放弃标注并关闭")).toBeTruthy();
    expect(count("annotate_close")).toBe(0);

    key({ key: "s", metaKey: true, ctrlKey: true });
    await waitFor(() => expect(count("commit_markup")).toBe(1));
    expect(await screen.findByText("已保存")).toBeTruthy();
    await waitFor(() => expect(count("annotate_close")).toBe(1));

    setImage("");
    await act(async () => { await emit("annotate-ready"); });
    expect(button("保存").disabled).toBe(true);
    expect(screen.getByText("没有待标注的截图")).toBeTruthy();
    key({ key: "Escape" });
    await waitFor(() => expect(calls.at(-1)).toEqual({ command: "annotate_close", args: { sessionId: null } }));
  });

  it("保存后立刻重开同一张截图，旧会话的自动关闭不会隐藏新画布", async () => {
    let id = 10;
    const { drag, calls } = await editor(null, () => ({
      id, title: "同一张截图", imageData: `data:image/png;base64,${id}`,
    }));
    drag([10, 5], [30, 20]);
    fireEvent.click(button("保存"));
    expect(await screen.findByText("已保存")).toBeTruthy();
    id++;
    await act(async () => { await emit("annotate-ready"); });
    await waitFor(() => expect(button("画笔").disabled).toBe(false));
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 250)); });
    expect(calls.some((call) => call.command === "annotate_close")).toBe(false);
    key({ key: "Escape" });
    await waitFor(() => expect(calls.at(-1)).toEqual({ command: "annotate_close", args: { sessionId: 11 } }));
  });

  it("切换失败保留原有画笔和撤销历史，关闭时仍保护未保存的内容", async () => {
    const { drag } = await editor(null, (command) => {
      if (command === "annotate_snapshot") throw new Error("快照文件已被移动或删除");
      return { id: 1, title: "原图", imageData: "data:image/png;base64,original" };
    });
    drag([2, 5], [40, 32]);
    await act(async () => { await emit("markup-request", "deleted"); });
    fireEvent.click(button("放弃标注"));
    expect(await screen.findByText(/快照文件已被移动或删除/)).toBeTruthy();
    key({ key: "w", ctrlKey: true });
    expect(await screen.findByRole("alertdialog")).toBeTruthy();
    fireEvent.click(button("取消"));
    key({ key: "z", ctrlKey: true });
    key({ key: "w", ctrlKey: true });
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("读取会话时排队的下一张已删除，仍能在当前截图上画笔并保存", async () => {
    const active = { id: 2, title: "当前截图", imageData: "data:image/png;base64,current" };
    let resolveRead!: (session: typeof active) => void;
    let reads = 0;
    const { drag, calls } = await editor(null, (command) => {
      if (command === "annotate_snapshot") throw new Error("找不到这条快照");
      if (++reads === 2) return new Promise<typeof active>((resolve) => { resolveRead = resolve; });
      return reads === 1 ? { ...active, id: 1 } : active;
    });
    await act(async () => { await emit("annotate-ready"); });
    await act(async () => { await emit("markup-request", "deleted"); });
    await act(async () => { resolveRead(active); });
    expect(await screen.findByText(/找不到这条快照/)).toBeTruthy();
    expect(button("画笔").disabled).toBe(false);
    drag([4, 3], [23, 15]);
    fireEvent.click(button("保存"));
    await waitFor(() => expect(calls.find((call) => call.command === "commit_markup")?.args)
      .toEqual(new Uint8Array([1, 2, 3])));
  });

  it("切换命令先返回时，后续请求也使用新会话，不依赖就绪事件", async () => {
    let id = 1;
    let finishSwitch!: () => void;
    const { calls } = await editor(null, (command, payload) => {
      if (command === "get_annotate_session") return { id, title: `截图${id}`, imageData: "data:image/png;base64,ok" };
      const args = invokeArgs(payload);
      if (args.replacing !== id) throw new Error("待标注的截图已更换，请重新打开标注");
      ++id;
      if (args.id === "b") return new Promise<void>((resolve) => { finishSwitch = resolve; });
    });
    await act(async () => { await emit("markup-request", "b"); });
    await act(async () => { await emit("markup-request", "c"); });
    await act(async () => { finishSwitch(); });
    expect(calls.filter((call) => call.command === "annotate_snapshot").map((call) => call.args))
      .toEqual([{ id: "b", replacing: 1 }, { id: "c", replacing: 2 }]);
    expect(id).toBe(3);
    expect(button("保存").disabled).toBe(false);
  });

  it("读取当前标注会话期间收到新截图切换请求时排队等待会话 ID，不会以空 replacing 循环触发", async () => {
    let resolveSession!: (session: { id: number; title: string; imageData: string }) => void;
    const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
    setupTauriMock((command, payload) => {
      calls.push({ command, args: invokeArgs(payload) });
      if (command === "get_annotate_session") {
        return new Promise((resolve) => {
          resolveSession = resolve;
        });
      }
      return undefined;
    }, { currentWindow: "annotate", shouldMockEvents: true });
    render(<AnnotateWindow />);
    await waitFor(() => expect(calls.some((c) => c.command === "get_annotate_session")).toBe(true));

    await act(async () => {
      await emit("markup-request", "snap-next");
    });
    expect(calls.filter((c) => c.command === "annotate_snapshot")).toHaveLength(0);

    await act(async () => {
      resolveSession({ id: 7, title: "首张", imageData: "data:image/png;base64,first" });
    });
    await waitFor(() =>
      expect(calls.filter((c) => c.command === "annotate_snapshot")).toEqual([
        { command: "annotate_snapshot", args: { id: "snap-next", replacing: 7 } },
      ]),
    );
  });

  it("保存中或「已保存」收尾阶段点击下一张截图不会丢失切换，连续快速点击只切换到最后一张且携带最新会话 ID", async () => {
    let session = { id: 1, title: "首张", imageData: "data:image/png;base64,first" };
    let resolveCommit!: (value: string | null) => void;
    let finishFirstSwitch!: () => void;
    const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
    setupTauriMock((command, payload) => {
      const args = invokeArgs(payload);
      calls.push({ command, args });
      if (command === "get_annotate_session") return session;
      if (command === "commit_markup") {
        return new Promise<string | null>((resolve) => {
          resolveCommit = resolve;
        });
      }
      if (command === "annotate_snapshot") {
        if (args.id === "snap-b") {
          return new Promise<void>((resolve) => {
            finishFirstSwitch = () => {
              session = { id: 2, title: "第二张", imageData: "data:image/png;base64,second" };
              void emit("annotate-ready").then(resolve);
            };
          });
        }
        if (args.id === "snap-d") {
          session = { id: 3, title: "第四张", imageData: "data:image/png;base64,fourth" };
          void emit("annotate-ready");
        }
      }
      return undefined;
    }, { currentWindow: "annotate", shouldMockEvents: true });

    vi.stubGlobal("Image", class {
      naturalWidth = 200;
      naturalHeight = 100;
      crossOrigin = "";
      onload?: () => void;
      set src(_value: string) { queueMicrotask(() => this.onload?.()); }
    });
    vi.stubGlobal("PointerEvent", MouseEvent);
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => { callback(performance.now()); return 0; });
    vi.stubGlobal("cancelAnimationFrame", () => {});
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(() => ({
      setTransform: vi.fn(), translate: vi.fn(),
      save: vi.fn(), restore: vi.fn(), clearRect: vi.fn(), drawImage: vi.fn(),
      beginPath: vi.fn(), moveTo: vi.fn(), lineTo: vi.fn(), quadraticCurveTo: vi.fn(), closePath: vi.fn(),
      stroke: vi.fn(), fill: vi.fn(), rect: vi.fn(), fillRect: vi.fn(), strokeRect: vi.fn(),
      arc: vi.fn(), clip: vi.fn(), setLineDash: vi.fn(),
      getImageData: () => ({ data: new Uint8ClampedArray([10, 20, 30, 255]) }),
      putImageData: vi.fn(),
    }) as unknown as CanvasRenderingContext2D);
    vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation((cb) => cb(new Blob([new Uint8Array([9])], { type: "image/png" })));

    render(<AnnotateWindow />);
    await waitFor(() => expect(button("保存").disabled).toBe(false));

    // 画一笔并点击保存，在 commit_markup 尚未落盘完成时连续点击 B -> C -> D
    const canvas = screen.getByLabelText("截图标注画布") as HTMLCanvasElement;
    canvas.setPointerCapture = vi.fn();
    vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 100, 50));
    fireEvent.pointerDown(canvas, { button: 0, clientX: 5, clientY: 5, pointerId: 1 });
    fireEvent.pointerMove(canvas, { clientX: 35, clientY: 25, pointerId: 1 });
    fireEvent.pointerUp(canvas, { button: 0, clientX: 35, clientY: 25, pointerId: 1 });
    fireEvent.click(button("保存"));
    await waitFor(() => expect(typeof resolveCommit).toBe("function"));

    // 保存落盘期间先请求切换到 snap-b
    await act(async () => {
      await emit("markup-request", "snap-b");
    });
    expect(calls.some((c) => c.command === "annotate_snapshot")).toBe(false);

    // 保存完成：不进入自动隐藏窗口倒计时，而是立即发起 snap-b 切换
    await act(async () => {
      resolveCommit(null);
    });
    await waitFor(() =>
      expect(calls.filter((c) => c.command === "annotate_snapshot")).toEqual([
        { command: "annotate_snapshot", args: { id: "snap-b", replacing: 1 } },
      ]),
    );
    expect(calls.some((c) => c.command === "annotate_close")).toBe(false);

    // snap-b 正在后台切换时用户又连续点击 snap-c、snap-d：合并中间项并用新会话 ID 2 切换到 snap-d
    await act(async () => {
      await emit("markup-request", "snap-c");
      await emit("markup-request", "snap-d");
    });
    expect(calls.filter((c) => c.command === "annotate_snapshot")).toHaveLength(1);

    await act(async () => {
      finishFirstSwitch();
    });
    await waitFor(() =>
      expect(calls.filter((c) => c.command === "annotate_snapshot")).toEqual([
        { command: "annotate_snapshot", args: { id: "snap-b", replacing: 1 } },
        { command: "annotate_snapshot", args: { id: "snap-d", replacing: 2 } },
      ]),
    );
    expect(calls.some((c) => c.command === "annotate_close")).toBe(false);
  });
});
