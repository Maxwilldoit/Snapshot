import { act, fireEvent, render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { emit } from "@tauri-apps/api/event";
import type { PetAsset, PetLayout, Settings } from "../types";
import { cropPetPlacement, mediaPlacement, petPlacement, petRenderCanvas, type PetRenderCanvas } from "../lib/petFrame";
import { petWindowSize } from "../lib/petSize";
import { setupTauriMock } from "../test/tauri";
import petStyles from "../styles/pet.css?raw";
import appStyles from "../styles/app.css?raw";

vi.mock("../lib/petAutoScale", () => ({ measurePetScale: vi.fn().mockResolvedValue(null) }));

const grok: PetAsset = {
  id: "pet-grok",
  name: "grok_pixel",
  path: "",
  entry: "gifs/grok_idle.gif",
  animations: [
    "gifs/grok_idle.gif",
    "gifs/grok_jump.gif",
    "gifs/grok_walk_left.gif",
    "gifs/grok_walk_right.gif",
    "gifs/grok_wave.gif",
  ],
};

function settingsWith(asset: PetAsset) {
  return {
    baseUrl: "",
    model: "",
    hasApiKey: false,
    templates: [{ id: "builtin-default", name: "默认", content: "x", builtin: true }],
    activeTemplateId: "builtin-default",
    selectedAppearanceId: asset.id,
    petAssets: [asset],
    petScale: 100,
    petWander: false,
    petRandomActions: false,
    petGravity: false,
    shortcuts: [],
      snapshotFormat: "png",
    saveDir: "",
    recordingDir: "",
    shutterSound: "crisp",
    customSoundPath: null,
    launchOnBoot: false,
    includeCursor: false,
    recordSystemAudio: false,
    recordMicrophone: false,
  } as Settings;
}

async function renderPet(
  asset: PetAsset = grok,
  overrides: Partial<Settings> = {},
  initialPosition = { x: 100, y: 100 },
  monitor: Record<string, unknown> | null = null,
  durations: Record<string, number> = {},
  geometry: {
    userAgent?: string;
    scale?: number;
    size?: { width: number; height: number };
    monitors?: Array<Record<string, unknown>>;
    readMonitor?: () => Record<string, unknown> | null | Promise<Record<string, unknown> | null>;
    commitBounds?: () => Promise<void>;
  } = {},
) {
  vi.useFakeTimers();
  const calls: string[] = [];
  const position = { ...initialPosition };
  const size = { ...(geometry.size ?? { width: 160, height: 160 }) };
  const sizes: Array<{ width: number; height: number }> = [];
  const shifts: Array<{ x: number; y: number }> = [];
  const canvases: Array<PetRenderCanvas | null> = [];
  setupTauriMock(
    (command, payload) => {
      calls.push(command);
      if (command === "load_settings") return { ...settingsWith(asset), ...overrides };
      if (command === "get_previous_app") return { id: null, pid: null, name: "", title: "" };
      if (command === "plugin:window|outer_position") return { ...position };
      if (command === "plugin:window|outer_size") return { ...size };
      if (command === "set_pet_bounds") {
        const args = payload as { x: number; y: number; width: number; height: number; shiftX: number; shiftY: number; canvas: PetRenderCanvas | null };
        return (geometry.commitBounds?.() ?? Promise.resolve()).then(() => {
          Object.assign(position, { x: args.x, y: args.y });
          const scale = geometry.scale ?? 1;
          Object.assign(size, { width: Math.round(args.width * scale), height: Math.round(args.height * scale) });
          sizes.push({ width: args.width, height: args.height });
          shifts.push({ x: args.shiftX, y: args.shiftY });
          canvases.push(args.canvas);
          return args.canvas ? { x: args.canvas.left - args.shiftX / scale, y: args.canvas.top - args.shiftY / scale } : { x: 0, y: 0 };
        });
      }
      if (command === "plugin:window|set_size") {
        const args = payload as { value: { size: { width: number; height: number } } };
        const scale = geometry.scale ?? 1;
        size.width = Math.round(args.value.size.width * scale);
        size.height = Math.round(args.value.size.height * scale);
        sizes.push({ ...args.value.size });
      }
      if (command === "set_pet_frame_shift") shifts.push(payload as { x: number; y: number });
      if (command === "plugin:window|scale_factor") return geometry.scale ?? 1;
      if (command === "plugin:window|current_monitor") return geometry.readMonitor ? geometry.readMonitor() : monitor;
      if (command === "plugin:window|available_monitors") return geometry.monitors ?? (monitor ? [monitor] : []);
      if (command === "pet_animation_duration") {
        const args = payload as { entry: string };
        return durations[args.entry] ?? 3000;
      }
      if (command === "plugin:window|set_position") {
        const args = payload as { value: { position: { x: number; y: number } } };
        position.x = args.value.position.x;
        position.y = args.value.position.y;
      }
      return undefined;
    },
    { currentWindow: "pet", shouldMockEvents: true, userAgent: geometry.userAgent },
  );
  if (!window.screen.availHeight) {
    vi.spyOn(window.screen, "availWidth", "get").mockReturnValue(1000);
    vi.spyOn(window.screen, "availHeight", "get").mockReturnValue(840);
  }
  // petSync 在模块加载时判断是不是 Tauri 环境，要在装好 mock 之后再加载
  vi.resetModules();
  const { PetWindow, CLICK_DELAY_MS } = await import("./PetWindow");
  const view = render(<PetWindow />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  await loadPetImages();
  return { ...view, calls, delay: CLICK_DELAY_MS, position, size, sizes, shifts, canvases };
}

// JSDOM 不加载图片；显式模拟 WebView 已加载的图片，慢加载用例则自行控制 load/decode。
const loadedImages = new WeakSet<HTMLImageElement>();
async function loadPetImages() {
  await act(async () => {
    for (const image of document.querySelectorAll<HTMLImageElement>(".pet-window img")) {
      if (loadedImages.has(image)) continue;
      loadedImages.add(image);
      fireEvent.load(image);
    }
  });
}

/** 桌宠上看得见的那张图：文件名（解码后）和是否镜像 */
function shown(container: HTMLElement) {
  const visible = [...container.querySelectorAll<HTMLImageElement>(".pet-window img")].filter((img) => !img.hidden);
  const img = visible.find((item) => item.classList.contains("pet-current")) ?? visible.at(-1);
  if (!img) throw new Error("桌宠没有可见画面");
  return { file: decodeURIComponent(img.src).split("/").pop(), flipped: img.classList.contains("pet-flip"), img };
}

/** 系统拖着窗口走：依次移到这些物理坐标 */
async function moveTo(...points: Array<[number, number]>) {
  for (const [x, y] of points) {
    await act(async () => {
      await emit("tauri://move", { x, y });
    });
    await loadPetImages();
  }
}

async function elapse(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
  await loadPetImages();
}

function click(container: HTMLElement) {
  fireEvent.pointerDown(container.querySelector(".pet-window")!, { button: 0, clientX: 10, clientY: 10 });
  fireEvent.pointerUp(window);
}

/** 按下并越过拖动阈值；之后窗口位置由 pointermove 直接驱动。 */
async function startDrag(container: HTMLElement, screenX = 100, screenY = 100) {
  const pet = container.querySelector(".pet-window")!;
  fireEvent.pointerDown(pet, { button: 0, clientX: 10, clientY: 10, screenX, screenY, pointerId: 1 });
  fireEvent.pointerMove(window, { clientX: 20, clientY: 10, screenX: screenX + 8, screenY, pointerId: 1 });
  await act(async () => { await vi.advanceTimersByTimeAsync(20); });
}

async function dragTo(screenX: number, screenY: number, wait = 16) {
  fireEvent.pointerMove(window, { clientX: 20, clientY: 10, screenX, screenY, pointerId: 1 });
  await act(async () => { await vi.advanceTimersByTimeAsync(wait); });
}

async function endDrag() {
  fireEvent.pointerUp(window, { pointerId: 1 });
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
}

describe("桌宠：点击切换，平时停在待机", () => {
  it("主窗口的形象详情样式不能把当前动画变成 sticky 或撑高媒体", async () => {
    render(<style>{petStyles + appStyles}</style>);
    const { container, delay } = await renderPet();
    const idle = shown(container).img;
    const style = getComputedStyle(idle);
    expect(style.position).not.toBe("sticky");
    expect(style.top).not.toBe("10px");
    expect(style.minHeight).not.toContain("100vh");
    await act(async () => click(container));
    await elapse(delay);
    expect(getComputedStyle(idle).position).toBe(style.position);
  });

  it("macOS 单击立即切换，连续点击不会打开启动台", async () => {
    const { container, calls } = await renderPet(grok, {}, undefined, null, {}, {
      userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_0) AppleWebKit/605.1.15",
    });
    await act(async () => click(container));
    await loadPetImages();
    expect(shown(container).file).toBe("grok_jump.gif");
    await act(async () => click(container));
    await loadPetImages();
    expect(shown(container).file).toBe("grok_wave.gif");
    expect(calls).not.toContain("show_launchpad");
  });

  it("非方形宠物的可视底边贴住窗口底部，拖到任务栏时脚不会被透明留白悬空", async () => {
    render(<style>{petStyles}</style>);
    const { container } = await renderPet();
    // jsdom 31 serialises keywords as percentages; both mean bottom-centred
    expect(["center bottom", "50% 100%"]).toContain(getComputedStyle(shown(container).img).objectPosition);
  });

  it("不会自己换动作", async () => {
    const { container } = await renderPet();
    await elapse(8000);
    expect(shown(container).file).toBe("grok_idle.gif");
    await elapse(8000);
    expect(shown(container).file).toBe("grok_idle.gif");
  });

  it("点一下换到下一个非走路动作，3 秒后回到待机，再点换到再下一个", async () => {
    const { container, calls, delay } = await renderPet();
    expect(shown(container).file).toBe("grok_idle.gif");

    await act(async () => click(container));
    expect(shown(container).file).toBe("grok_idle.gif");
    await elapse(delay);
    expect(shown(container).file).toBe("grok_jump.gif");
    expect(calls).not.toContain("show_launchpad");
    await elapse(2999);
    expect(shown(container).file).toBe("grok_jump.gif");
    await elapse(1);
    expect(shown(container).file).toBe("grok_idle.gif");

    await act(async () => click(container));
    await elapse(delay);
    expect(shown(container).file).toBe("grok_wave.gif");
    await elapse(3000);
    expect(shown(container).file).toBe("grok_idle.gif");

    await act(async () => click(container));
    await elapse(delay);
    expect(shown(container).file).toBe("grok_jump.gif");
  });

  it("3 秒内再点一下会换到下一个，并重新计算回待机的时间", async () => {
    const { container, delay } = await renderPet();
    await act(async () => click(container));
    await elapse(delay);
    expect(shown(container).file).toBe("grok_jump.gif");
    await elapse(2000);
    await act(async () => click(container));
    await elapse(delay);
    expect(shown(container).file).toBe("grok_wave.gif");
    await elapse(2000);
    expect(shown(container).file).toBe("grok_wave.gif");
    await elapse(1000);
    expect(shown(container).file).toBe("grok_idle.gif");
  });

  it("按 GIF 一轮的实际时长回到待机，并用叠化完成最后交接", async () => {
    const { container, delay } = await renderPet(
      grok,
      {},
      { x: 100, y: 100 },
      null,
      { "gifs/grok_jump.gif": 1250 },
    );
    await act(async () => click(container));
    await elapse(delay);
    const action = shown(container).img;
    expect(shown(container).file).toBe("grok_jump.gif");

    await elapse(1249);
    expect(shown(container).file).toBe("grok_jump.gif");
    await elapse(1);
    expect(shown(container).file).toBe("grok_idle.gif");
    expect(container.querySelector(".pet-crossfade-out")).toBeTruthy();
    expect(action.isConnected).toBe(true);

    await elapse(180);
    expect(container.querySelector(".pet-crossfade-out")).toBeNull();
    expect(action.isConnected).toBe(false);
  });

  it("双击打开启动台，动作留在待机，下一次单击仍从下一个动作开始", async () => {
    const { container, calls, delay } = await renderPet();
    await act(async () => click(container));
    await elapse(120);
    await act(async () => click(container));
    await elapse(delay);
    expect(shown(container).file).toBe("grok_idle.gif");
    expect(calls).toContain("show_launchpad");

    calls.length = 0;
    await act(async () => click(container));
    await elapse(delay);
    expect(calls).not.toContain("show_launchpad");
    expect(shown(container).file).toBe("grok_jump.gif");
  });

  it("除了待机没有别的可切换动作时，点击仍停在待机", async () => {
    const { container, delay } = await renderPet({
      ...grok,
      animations: ["gifs/grok_idle.gif", "gifs/grok_walk_left.gif", "gifs/grok_walk_right.gif"],
    });
    await act(async () => click(container));
    await elapse(delay + 3000);
    expect(shown(container).file).toBe("grok_idle.gif");
  });

  it("plays a mapped event briefly, then returns to the current action", async () => {
    const asset = { ...grok, eventActions: { "capture.success": "gifs/grok_jump.gif" } } satisfies PetAsset;
    const { container } = await renderPet(asset);

    await act(async () => {
      await emit("pet-event", "capture.success");
    });
    await loadPetImages();
    expect(shown(container).file).toBe("grok_jump.gif");
    await elapse(3000);
    expect(shown(container).file).toBe("grok_idle.gif");
  });

  it("does not put event-only animations into the click cycle", async () => {
    const asset = { ...grok, eventActions: { "capture.success": "gifs/grok_jump.gif" } } satisfies PetAsset;
    const { container, delay } = await renderPet(asset);

    await act(async () => click(container));
    await elapse(delay);
    expect(shown(container).file).toBe("grok_wave.gif");
  });

  it("keeps manual-pause and recording states above one-shot event animations", async () => {
    const asset = {
      ...grok,
      eventActions: { "capture.success": "gifs/grok_wave.gif" },
      stateActions: { "shortcuts-paused": "gifs/grok_jump.gif", recording: "gifs/grok_wave.gif" },
    } satisfies PetAsset;
    const { container } = await renderPet(asset);

    await act(async () => {
      await emit("settings-changed", { ...settingsWith(asset), shortcutsPaused: true });
      await emit("pet-event", "capture.success");
    });
    await loadPetImages();
    expect(shown(container).file).toBe("grok_jump.gif");
    await elapse(3000);
    expect(shown(container).file).toBe("grok_jump.gif");

    await act(async () => {
      await emit("recording-changed", { phase: "recording", target: "Test", startedAt: 1 });
      await emit("settings-changed", { ...settingsWith(asset), shortcutsPaused: false });
    });
    await loadPetImages();
    expect(shown(container).file).toBe("grok_wave.gif");
    await act(async () => {
      await emit("recording-changed", { phase: "idle", target: null, startedAt: null });
    });
    await loadPetImages();
    expect(shown(container).file).toBe("grok_idle.gif");
  });
});

describe("桌宠：重力", () => {
  const monitor = {
    name: "test",
    scaleFactor: 1,
    position: { x: 0, y: 0 },
    size: { width: 1000, height: 800 },
    workArea: { position: { x: 0, y: 0 }, size: { width: 1000, height: 740 } },
  };

  it("开启后会从悬空位置落回当前屏幕工作区底部", async () => {
    const { position } = await renderPet(grok, { petGravity: true }, { x: 100, y: 100 }, monitor);
    await elapse(1000);
    expect(position).toEqual({ x: 100, y: 580 });
  });

  it("拖起来松手后落回底部，而不是等窗口自己停顿", async () => {
    const { container, position } = await renderPet(grok, { petGravity: true }, { x: 100, y: 580 }, monitor);
    await startDrag(container, 100, 100);
    await dragTo(100, 40);
    expect(position.y).toBeLessThan(580);

    await endDrag();
    await elapse(1000);
    expect(position.y).toBe(580);
  });

  it("关闭后放在哪里就停在哪里", async () => {
    const { position } = await renderPet(grok, { petGravity: false }, { x: 240, y: 210 }, monitor);
    await elapse(1000);
    expect(position).toEqual({ x: 240, y: 210 });
  });

  it("向下拖过任务栏时停在任务栏上沿，不和原生边界来回抢位置", async () => {
    const { container, position } = await renderPet(
      grok,
      { petGravity: false },
      { x: 100, y: 580 },
      monitor,
    );
    await startDrag(container, 100, 100);
    await dragTo(100, 400);
    expect(position.y).toBe(580);

    await endDrag();
    expect(position.y).toBe(580);
  });

  function widePet() {
    vi.spyOn(window.screen, "availWidth", "get").mockReturnValue(1000);
    vi.spyOn(window.screen, "availHeight", "get").mockReturnValue(840);
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return new DOMRect(parseFloat(this.style.left), parseFloat(this.style.top),
        parseFloat(this.style.width), parseFloat(this.style.height));
    });
    return { ...grok, layout: {
      baseWidth: 640, baseHeight: 360, anchorX: 320, anchorY: 330,
      frames: grok.animations.map((entry) => ({ entry, width: 640, height: 360, anchorX: 320, anchorY: 330 })),
    } };
  }

  it.each([false, true])("横向画布的透明下边距不会提前挡住下拉，松手和换动作不回弹（重力 %s）", async (petGravity) => {
    const asset = widePet();
    const { container, position, delay } = await renderPet(asset, { petGravity }, { x: 100, y: 580 }, monitor);
    await elapse(1000);
    await startDrag(container);
    await dragTo(100, 400);
    // 160px 虚拟方窗裁掉顶部 34px，脚底相对紧致窗口为 82.5625px。
    expect(position.y).toBe(657);
    await endDrag();
    await elapse(1000);
    expect(position.y).toBe(657);
    await act(async () => click(container));
    await elapse(delay + 3100);
    expect(position.y).toBe(657);
  });

  it("macOS Retina 下收紧窗口后仍按物理脚底贴住 Dock", async () => {
    const asset = widePet();
    const retina = { ...monitor, scaleFactor: 2,
      workArea: { position: { x: -2000, y: 50 }, size: { width: 2000, height: 1480 } } };
    const { container, position } = await renderPet(asset, {}, { x: -1000, y: 1000 }, retina, {}, {
      userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_0) AppleWebKit/605.1.15",
      scale: 2, size: { width: 320, height: 320 },
    });
    await elapse(32);
    await startDrag(container);
    await dragTo(100, 600);
    expect(position.y).toBe(1364); // 50 + 1480 - 82.5625 * 2，向内取整。
    await endDrag();
    expect(position.y).toBe(1364);
  });

  it("透明视频尚未完整测量时按整张动作画布限位，避免首轮动作被裁坏", async () => {
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("pet-framed")
        ? new DOMRect(parseFloat(this.style.left), parseFloat(this.style.top), parseFloat(this.style.width), parseFloat(this.style.height))
        : new DOMRect(0, 0, 160, 160);
    });
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(96);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(96);
    vi.spyOn(HTMLVideoElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    const data = new Uint8ClampedArray(96 * 96 * 4);
    for (let y = 12; y < 72; y++) {
      for (let x = 24; x < 72; x++) data[(y * 96 + x) * 4 + 3] = 255;
    }
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      clearRect: vi.fn(), drawImage: vi.fn(), getImageData: () => ({ data }),
    } as unknown as CanvasRenderingContext2D);
    const { container, position } = await renderPet({ ...grok, entry: "idle.webm", animations: ["idle.webm"] },
      {}, { x: 100, y: 580 }, monitor);
    await act(async () => { fireEvent.loadedData(container.querySelector("video")!); });
    await elapse(32);
    await startDrag(container);
    await dragTo(100, 400);
    expect(position.y).toBe(621); // 完整画布兜底；测完一轮后才收紧到 alpha 底边。
    await endDrag();
    expect(position.y).toBe(621);
  });
});

describe("桌宠：左右屏幕边界", () => {
  const monitor = {
    name: "test", scaleFactor: 1,
    position: { x: 0, y: 0 }, size: { width: 1000, height: 900 },
    workArea: { position: { x: 0, y: 0 }, size: { width: 1000, height: 840 } },
  };

  function mediaBox() {
    vi.spyOn(window.screen, "availWidth", "get").mockReturnValue(1000);
    vi.spyOn(window.screen, "availHeight", "get").mockReturnValue(840);
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("pet-framed")
        ? new DOMRect(parseFloat(this.style.left), parseFloat(this.style.top), parseFloat(this.style.width), parseFloat(this.style.height))
        : new DOMRect(0, 0, 160, 160);
    });
    vi.spyOn(HTMLImageElement.prototype, "naturalWidth", "get").mockReturnValue(80);
    vi.spyOn(HTMLImageElement.prototype, "naturalHeight", "get").mockReturnValue(160);
  }

  it.each([false, true])("可见内容在拖动时贴齐左右边缘，松手不再按透明方窗回弹（重力 %s）", async (petGravity) => {
    mediaBox();
    const { container, position } = await renderPet(grok, { petGravity }, { x: 100, y: 680 }, monitor);
    await elapse(32);
    await startDrag(container);
    await dragTo(-1000, 100);
    expect(position.x).toBe(-2);
    await endDrag();
    await elapse(1000);
    expect(position).toEqual({ x: -2, y: petGravity ? 682 : 680 });

    await startDrag(container);
    await dragTo(2000, 100);
    expect(position.x).toBe(920);
    await endDrag();
    await elapse(1000);
    expect(position).toEqual({ x: 920, y: petGravity ? 682 : 680 });
  });

  it("200% DPI 下使用物理边界，负原点屏幕的透明留白可以越界", async () => {
    mediaBox();
    const left = {
      ...monitor, scaleFactor: 2,
      position: { x: -2000, y: 0 }, size: { width: 2000, height: 1800 },
      workArea: { position: { x: -2000, y: 0 }, size: { width: 2000, height: 1680 } },
    };
    const { container, position } = await renderPet(grok, {}, { x: -1000, y: 200 }, left, {}, {
      scale: 2, size: { width: 320, height: 320 },
    });
    await elapse(32);
    await startDrag(container);
    await dragTo(-2000, 100);
    expect(position.x).toBe(-2004);
    await endDrag();
    expect(position.x).toBe(-2004);
    await startDrag(container);
    await dragTo(2000, 100);
    expect(position.x).toBe(-160);
    await endDrag();
    expect(position.x).toBe(-160);
  });

  it("恢复屏幕外旧坐标后，下落不会继续写入校准前的横坐标", async () => {
    mediaBox();
    const { position } = await renderPet(grok, { petGravity: true }, { x: -200, y: 100 }, monitor);
    await elapse(1000);
    expect(position).toEqual({ x: -2, y: 682 });
  });

  it("快速拖完才拿到屏幕信息时，落在最后位置且不能覆盖下一次拖动", async () => {
    mediaBox();
    let delayed: Promise<typeof monitor> | undefined;
    const { container, position } = await renderPet(grok, {}, { x: 100, y: 100 }, monitor, {}, {
      readMonitor: () => delayed ?? monitor,
    });
    await elapse(32);
    const start = { ...position };
    let release!: (value: typeof monitor) => void;
    const quickDrag = async () => {
      delayed = new Promise((resolve) => { release = resolve; });
      await startDrag(container);
      await dragTo(135, 110);
      await endDrag();
      delayed = undefined;
    };
    await quickDrag();
    expect(position).toEqual(start);
    await act(async () => { release(monitor); });
    expect(position).toEqual({ x: start.x + 35, y: start.y + 10 });

    await quickDrag();
    await startDrag(container);
    await dragTo(80, 100);
    expect(position.x).toBe(start.x + 15);
    await act(async () => { release(monitor); });
    expect(position.x).toBe(start.x + 15);
    await endDrag();
  });

  it("上一轮松手的边界查询晚到时，不会打断新一轮拖拽", async () => {
    mediaBox();
    let delayed: Promise<typeof monitor> | undefined;
    let release!: (value: typeof monitor) => void;
    const { container, position } = await renderPet(grok, {}, { x: 100, y: 100 }, monitor, {}, {
      readMonitor: () => {
        const result = delayed ?? monitor;
        delayed = undefined;
        return result;
      },
    });
    await elapse(32);
    await startDrag(container);
    await dragTo(150, 100);
    delayed = new Promise((resolve) => { release = resolve; });
    await endDrag();

    await startDrag(container);
    await dragTo(100, -100);
    expect(position.y).toBe(-100);
    await act(async () => { release(monitor); });
    expect(position.y).toBe(-100);
    await endDrag();
    expect(position.y).toBe(0);
  });

  it("相邻显示器接缝允许跨过，直到整个桌面的右侧边缘才停止", async () => {
    mediaBox();
    const right = { ...monitor, position: { x: 1000, y: 0 },
      workArea: { ...monitor.workArea, position: { x: 1000, y: 0 } } };
    const { container, position } = await renderPet(grok, {}, { x: 800, y: 100 }, monitor, {}, { monitors: [monitor, right] });
    await elapse(32);
    await startDrag(container);
    await dragTo(400, 100);
    expect(position.x).toBe(1139);
    await endDrag();
    expect(position.x).toBe(1139);
    await startDrag(container);
    await dragTo(3000, 100);
    expect(position.x).toBe(1920);
    await endDrag();
    expect(position.x).toBe(1920);
  });

  it("靠边后切换尺寸不同的锚点动作，返回待机时仍保留角色的横向基准", async () => {
    mediaBox();
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return new DOMRect(parseFloat(this.style.left), parseFloat(this.style.top), parseFloat(this.style.width), parseFloat(this.style.height));
    });
    const asset = { ...grok, layout: { baseWidth: 100, baseHeight: 200, anchorX: 50, anchorY: 190,
      frames: [
        { entry: grok.entry, width: 100, height: 200, anchorX: 50, anchorY: 190 },
        { entry: grok.animations[1], width: 200, height: 360, anchorX: 60, anchorY: 350 },
      ] } };
    const { container, position, delay } = await renderPet(asset, {}, { x: 0, y: 100 }, monitor);
    await elapse(32);
    await startDrag(container);
    await dragTo(-1000, 100);
    await endDrag();
    const edgeX = position.x;
    expect(edgeX).toBeLessThan(0);
    await act(async () => click(container));
    await elapse(delay);
    await elapse(3200);
    await elapse(180);
    expect(position.x).toBe(edgeX);
  });

  it("带 pet.json 的透明 WebM 首轮先按完整画布贴边，不提前裁掉短暂动作", async () => {
    mediaBox();
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(96);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(96);
    vi.spyOn(HTMLVideoElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    const data = new Uint8ClampedArray(96 * 96 * 4);
    for (let y = 0; y < 96; y += 1) {
      for (let x = 24; x < 72; x += 1) data[(y * 96 + x) * 4 + 3] = 255;
    }
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      clearRect: vi.fn(), drawImage: vi.fn(), getImageData: () => ({ data }),
    } as unknown as CanvasRenderingContext2D);
    const asset = { ...grok, entry: "idle.webm", animations: ["idle.webm"],
      layout: { baseWidth: 96, baseHeight: 96, anchorX: 48, anchorY: 96,
        frames: [{ entry: "idle.webm", width: 96, height: 96, anchorX: 48, anchorY: 96 }] } };
    const { container, position } = await renderPet(asset, {}, { x: 100, y: 100 }, monitor);
    await act(async () => { fireEvent.loadedData(container.querySelector("video")!); });
    await elapse(32);
    await startDrag(container);
    await dragTo(-1000, 100);
    expect(position.x).toBe(-41);
    await endDrag();
    expect(position.x).toBe(-41);
  });
});

describe("桌宠：空闲行为", () => {
  it("开启自由走动后，桌面宠物会自己沿当前屏幕移动", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0.9);
    const monitor = {
      name: "test",
      scaleFactor: 1,
      position: { x: 0, y: 0 },
      size: { width: 1000, height: 800 },
      workArea: { position: { x: 0, y: 0 }, size: { width: 1000, height: 740 } },
    };
    const { position } = await renderPet(
      grok,
      { petWander: true, petRandomActions: false, petGravity: false },
      { x: 100, y: 100 },
      monitor,
    );

    await elapse(7000);
    expect(position.x).toBeGreaterThan(100);
  });
});

describe("桌宠：拖动时走路", () => {
  it("越过起拖阈值立即移窗，同一帧的后续移动只提交最新位置", async () => {
    const { container, calls, position } = await renderPet(grok, {}, { x: 100, y: 100 }, null, {}, {
      userAgent: "Macintosh; Mac OS X",
    });
    await elapse(40);
    const start = { ...position };
    const moves = () => calls.filter((name) => name === "plugin:window|set_position").length;
    const initialMoves = moves();
    fireEvent.pointerDown(container.querySelector(".pet-window")!, {
      button: 0, clientX: 10, clientY: 10, screenX: 100, screenY: 100, pointerId: 1,
    });
    await dragTo(112, 100, 0);
    expect(position.x).toBe(start.x + 12);
    expect(moves()).toBe(initialMoves + 1);
    await dragTo(119, 100, 0);
    await dragTo(131, 100, 0);
    expect(moves()).toBe(initialMoves + 1);
    await elapse(16);
    expect(position.x).toBe(start.x + 31);
    expect(moves()).toBe(initialMoves + 2);
    await endDrag();
    expect(calls).not.toContain("set_pet_hitbox");
  });

  it("Windows 仍会更新桌宠的原生点击范围", async () => {
    const { calls } = await renderPet();
    expect(calls).toContain("set_pet_hitbox");
  });

  it("往右拖显示向右走，往左拖显示向左走，松手立即回到原来的动作", async () => {
    const { container } = await renderPet();
    await startDrag(container, 100, 100);
    await dragTo(112, 100);
    expect(shown(container)).toMatchObject({ file: "grok_walk_right.gif", flipped: false });

    await dragTo(104, 100);
    await dragTo(96, 101);
    expect(shown(container)).toMatchObject({ file: "grok_walk_left.gif", flipped: false });

    await endDrag();
    expect(shown(container).file).toBe("grok_idle.gif");
  });

  it("一直在拖就一直走，不会中途变回去", async () => {
    const { container } = await renderPet();
    await startDrag(container, 0, 0);
    for (let x = 10; x <= 100; x += 10) {
      await dragTo(x, 0, 200);
    }
    expect(shown(container).file).toBe("grok_walk_right.gif");
  });

  it("走路图一开始就藏在同一格里，拖起来直接换上，不重新加载", async () => {
    const { container } = await renderPet();
    const images = [...container.querySelectorAll<HTMLImageElement>(".pet-window img")];
    const walkRight = images.find((img) => decodeURIComponent(img.src).endsWith("grok_walk_right.gif"));
    expect(walkRight?.hidden).toBe(true);
    expect(decodeURIComponent(walkRight!.src)).toContain("pet-walk/");

    await startDrag(container, 0, 0);
    await dragTo(20, 0);
    expect(shown(container).img).toBe(walkRight);
    expect(container.querySelectorAll(".pet-window img")).toHaveLength(images.length);
  });

  it("上下拖不算走路", async () => {
    const { container } = await renderPet();
    const pet = container.querySelector(".pet-window")!;
    fireEvent.pointerDown(pet, { button: 0, clientX: 10, clientY: 10, screenX: 0, screenY: 0, pointerId: 1 });
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    await dragTo(2, 30);
    expect(shown(container).file).toBe("grok_idle.gif");
  });

  it("只有向右走的图时，往左拖把它镜像过来", async () => {
    const { container } = await renderPet({
      ...grok,
      animations: ["gifs/grok_idle.gif", "gifs/grok_walk_right.gif"],
    });
    await startDrag(container, 50, 0);
    await dragTo(40, 0);
    expect(shown(container)).toMatchObject({ file: "grok_walk_right.gif", flipped: true });
  });

  it("包里没有走路动作时拖动照常显示原来的动作", async () => {
    const { container } = await renderPet({
      ...grok,
      animations: ["gifs/grok_idle.gif", "gifs/grok_wave.gif"],
    });
    await startDrag(container, 0, 0);
    await dragTo(20, 0);
    expect(shown(container).file).toBe("grok_idle.gif");
  });
});

describe("桌宠：动作画面交接", () => {
  it("macOS 原生裁切固定画布；窗口更新前后、叠化收紧时 DOM 画面坐标都不改变", async () => {
    const idle = { entry: "idle.gif", width: 100, height: 100, anchorX: 50, anchorY: 90 };
    const action = { entry: "action.gif", width: 200, height: 180, anchorX: 60, anchorY: 170 };
    const layout = { baseWidth: 100, baseHeight: 100, anchorX: 50, anchorY: 90, frames: [idle, action] };
    let pending: Promise<void> | undefined;
    let commit!: () => void;
    const { container, calls, canvases, sizes } = await renderPet({ ...grok, entry: idle.entry, animations: [idle.entry, action.entry], layout },
      {}, undefined, null, {}, { userAgent: "Macintosh", scale: 2, commitBounds: () => pending ?? Promise.resolve() });
    const old = shown(container).img;
    const before = { left: old.style.left, top: old.style.top };
    const backing = canvases.at(-1)!;
    const initialSize = sizes.at(-1)!;
    calls.length = 0;
    pending = new Promise<void>((resolve) => { commit = resolve; });
    await act(async () => click(container));
    await loadPetImages();
    expect(calls).toContain("set_pet_bounds");
    expect(calls).not.toContain("plugin:window|set_position");
    expect(calls).not.toContain("plugin:window|set_size");
    expect(calls).not.toContain("set_pet_frame_shift");
    expect({ left: old.style.left, top: old.style.top }).toEqual(before);
    expect(old.classList.contains("pet-crossfade-out")).toBe(true);
    const next = shown(container).img;
    const nextStyle = next.getAttribute("style");
    await act(async () => { pending = undefined; commit(); });
    // Crucially, no DOM compensation after native commit either: that would
    // still leave a frame at the wrong origin while waiting for WebKit's paint.
    expect({ left: old.style.left, top: old.style.top }).toEqual(before);
    expect(next.getAttribute("style")).toBe(nextStyle);
    expect(old.isConnected).toBe(true);
    expect(sizes.at(-1)).not.toEqual(initialSize);
    expect(canvases.every((canvas) => JSON.stringify(canvas) === JSON.stringify(backing))).toBe(true);
    await elapse(180);
    expect(old.isConnected).toBe(false);
    expect(next.getAttribute("style")).toBe(nextStyle);
    expect(canvases.at(-1)).toEqual(backing);
  });

  it("macOS 首帧直接使用导入时算好的完整外框，不因当前帧较窄而裁掉后段动作", async () => {
    vi.spyOn(HTMLImageElement.prototype, "naturalWidth", "get").mockReturnValue(100);
    vi.spyOn(HTMLImageElement.prototype, "naturalHeight", "get").mockReturnValue(100);
    vi.spyOn(HTMLImageElement.prototype, "complete", "get").mockReturnValue(true);
    let left = 40, right = 60;
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      clearRect: vi.fn(), drawImage: vi.fn(), getImageData: () => {
        const data = new Uint8ClampedArray(100 * 100 * 4);
        for (let y = 20; y < 80; y++) for (let x = left; x < right; x++) data[(y * 100 + x) * 4 + 3] = 255;
        return { data };
      },
    } as unknown as CanvasRenderingContext2D);
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return new DOMRect(parseFloat(this.style.left), parseFloat(this.style.top), parseFloat(this.style.width), parseFloat(this.style.height));
    });
    const asset = {
      ...grok,
      animations: [grok.entry],
      actionBounds: {
        [grok.entry]: {
          width: 100,
          height: 100,
          bounds: { left: .3, top: .2, width: .4, height: .6 },
        },
      },
    };
    const { container, size, canvases } = await renderPet(
      asset, {}, undefined, null, {}, { userAgent: "Macintosh" },
    );
    const image = shown(container).img;
    const style = image.getAttribute("style");
    const initialWidth = size.width;
    const backing = canvases.at(-1)!;
    expect(backing).toEqual(petRenderCanvas(160, null));
    expect(size.width).toBeLessThan(backing.width / 2);
    left = 30; right = 70;
    await elapse(250);
    expect(size.width).toBe(initialWidth);
    expect(image.getAttribute("style")).toBe(style);
    expect(canvases.at(-1)).toEqual(backing);
    // Return to ordinary icon: reset native WebView layout and drop overscan.
    await act(async () => { await emit("settings-changed", { ...settingsWith(grok), selectedAppearanceId: "app-icon" }); });
    expect(canvases.at(-1)).toBeNull();
  });

  it("等待解码和交接时不移动已挂载的 GIF 节点，避免 WebView 重置动画", async () => {
    const { container, delay } = await renderPet();
    const mounted = new Set(container.querySelectorAll("img"));
    const removed: Node[] = [];
    const observer = new MutationObserver((records) => {
      for (const record of records) removed.push(...record.removedNodes);
    });
    observer.observe(container, { childList: true, subtree: true });
    try {
      await act(async () => click(container));
      await act(async () => { await vi.advanceTimersByTimeAsync(delay); });
      // 新动作尚未解码时，旧图和预加载的走路图都必须留在原来的 DOM 位置。
      expect(removed.filter((node) => mounted.has(node as HTMLImageElement))).toEqual([]);

      const next = container.querySelector<HTMLImageElement>("img.pet-action[hidden]")!;
      removed.length = 0;
      await loadPetImages();
      expect(shown(container).img).toBe(next);
      expect(removed).toEqual([]);
    } finally {
      observer.disconnect();
    }
  });

  it("首帧和新动作始终不透明，只让覆盖在上层的旧画面淡出", async () => {
    render(<style>{petStyles}</style>);
    const { container, delay } = await renderPet();
    const idle = shown(container).img;
    expect(getComputedStyle(idle).animation).toBe("none");
    expect(getComputedStyle(idle).opacity).toBe("1");

    await act(async () => click(container));
    await elapse(delay);
    const next = shown(container).img;
    expect(getComputedStyle(next).animation).toBe("none");
    expect(getComputedStyle(next).opacity).toBe("1");
    expect(Number(getComputedStyle(idle).zIndex)).toBeGreaterThan(Number(getComputedStyle(next).zIndex));
    expect(getComputedStyle(idle).animation).toContain("pet-crossfade-out");
  });

  it("连续事件打断交接时保留不透明的新图，旧定时器不会提前结束下一次交接", async () => {
    render(<style>{petStyles}</style>);
    const asset = { ...grok, eventActions: {
      "capture.success": "gifs/grok_jump.gif",
      "capture.failure": "gifs/grok_wave.gif",
    } } satisfies PetAsset;
    const { container } = await renderPet(asset);
    await act(async () => { await emit("pet-event", "capture.success"); });
    await loadPetImages();
    const first = shown(container).img;
    await elapse(90);

    await act(async () => { await emit("pet-event", "capture.failure"); });
    expect(shown(container).img).toBe(first);
    expect(getComputedStyle(first).opacity).toBe("1");
    await loadPetImages();
    const next = shown(container).img;
    expect(shown(container).file).toBe("grok_wave.gif");
    expect(getComputedStyle(next).opacity).toBe("1");
    expect(getComputedStyle(next).animation).toBe("none");

    await elapse(90);
    expect(first.isConnected).toBe(true);
    expect(first.classList.contains("pet-crossfade-out")).toBe(true);
    await elapse(90);
    expect(first.isConnected).toBe(false);
    expect(shown(container).img).toBe(next);
  });

  it("新动作解码前保留旧节点，准备好后直接显示已加载的节点，返回待机时也不留空白", async () => {
    const { container, delay } = await renderPet();
    const idle = shown(container).img;
    await act(async () => click(container));
    await act(async () => { await vi.advanceTimersByTimeAsync(delay); });

    const next = container.querySelector<HTMLImageElement>("img.pet-action[hidden]")!;
    expect(decodeURIComponent(next.src)).toContain("grok_jump.gif");
    let finishDecode!: () => void;
    next.decode = vi.fn(() => new Promise<void>((resolve) => { finishDecode = resolve; }));
    await act(async () => { fireEvent.load(next); });
    expect(shown(container).img).toBe(idle);
    expect(next.hidden).toBe(true);

    await act(async () => { finishDecode(); });
    expect(shown(container).img).toBe(next);
    expect(idle.isConnected).toBe(true);
    expect(idle.classList.contains("pet-crossfade-out")).toBe(true);
    expect(next.classList.contains("pet-current")).toBe(true);
    expect(container.querySelectorAll("img").length).toBeLessThanOrEqual(4);

    await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
    expect(shown(container).img).toBe(next);
    await loadPetImages();
    expect(shown(container).file).toBe("grok_idle.gif");
  });

  it("新动作读取失败时保留当前画面，后续动作仍可正常切换", async () => {
    const { container, delay } = await renderPet();
    const idle = shown(container).img;
    await act(async () => click(container));
    await act(async () => { await vi.advanceTimersByTimeAsync(delay); });
    const failed = container.querySelector<HTMLImageElement>("img.pet-action[hidden]")!;
    fireEvent.error(failed);
    expect(shown(container).img).toBe(idle);
    expect(failed.hidden).toBe(true);

    await act(async () => click(container));
    await elapse(delay);
    expect(shown(container).file).toBe("grok_wave.gif");
    expect(failed.isConnected).toBe(false);
  });

  it("重复事件重新准备画面，过期解码不能覆盖后来动作，也不会累积隐藏图片", async () => {
    const asset = { ...grok, eventActions: { "capture.success": "gifs/grok_jump.gif" } } satisfies PetAsset;
    const { container } = await renderPet(asset);
    const idle = shown(container).img;
    await act(async () => { await emit("pet-event", "capture.success"); });
    const stale = container.querySelector<HTMLImageElement>("img.pet-action[hidden]")!;
    let finishStale!: () => void;
    stale.decode = vi.fn(() => new Promise<void>((resolve) => { finishStale = resolve; }));
    await act(async () => { fireEvent.load(stale); });

    await act(async () => { await emit("pet-event", "capture.success"); });
    expect(stale.isConnected).toBe(false);
    await act(async () => { finishStale(); });
    expect(shown(container).img).toBe(idle);
    await loadPetImages();
    expect(shown(container).file).toBe("grok_jump.gif");

    for (let count = 0; count < 5; count += 1) {
      const previous = shown(container).img;
      await act(async () => { await emit("pet-event", "capture.success"); });
      expect(shown(container).img).toBe(previous);
      expect(container.querySelectorAll("img").length).toBeLessThanOrEqual(5);
      await loadPetImages();
      expect(shown(container).img).not.toBe(previous);
      expect(previous.classList.contains("pet-crossfade-out")).toBe(true);
      await elapse(180);
      expect(previous.isConnected).toBe(false);
    }
  });
});

describe("桌宠：应用图标和自定义宠物的大小", () => {
  it("普通素材首次测量后自动放大，切换和切回沿用各自缓存，不跟随动作反复测量", async () => {
    vi.spyOn(window.screen, "availWidth", "get").mockReturnValue(1000);
    vi.spyOn(window.screen, "availHeight", "get").mockReturnValue(1200);
    const small = { ...grok, id: "auto-small", name: "任意名字" };
    const normal = { ...grok, id: "auto-normal", name: "任意名字" };
    const { measurePetScale } = await import("../lib/petAutoScale");
    const measured = vi.mocked(measurePetScale).mockImplementation(async (asset) => asset.id === small.id ? 200 : 100);
    measured.mockClear();
    const saved = { ...settingsWith(small), petAssets: [small, normal] };
    const { container, delay } = await renderPet(small, saved);
    const size = () => container.querySelector<HTMLElement>(".pet-window")!.style.getPropertyValue("--pet-icon-size");
    expect(size()).toBe("376px");
    await act(async () => click(container));
    await elapse(delay);
    expect(size()).toBe("376px");
    expect(measured).toHaveBeenCalledTimes(1);
    await act(async () => { await emit("settings-changed", { ...saved, selectedAppearanceId: normal.id }); });
    await elapse(0);
    expect(size()).toBe("186px");
    await act(async () => { await emit("settings-changed", saved); });
    await elapse(0);
    expect(size()).toBe("376px");
    expect(measured).toHaveBeenCalledTimes(2);
    // 同一 id/路径更新素材元数据时重新适配，事件读取的也必须是新素材。
    measured.mockResolvedValue(160);
    await act(async () => {
      await emit("settings-changed", { ...saved, petAssets: [{ ...small, sizeBytes: 42 }, normal] });
    });
    await elapse(0);
    expect(size()).toBe("300px");
    expect(measured).toHaveBeenCalledTimes(3);
    measured.mockResolvedValue(null);
  });

  it("同一缩放下切换宠物会放大，移动和换屏缩放保留当前外观，切回图标恢复原大小", async () => {
    localStorage.setItem("snapshot-pet-base-scales", JSON.stringify({ "pet-enlarged": 200 }));
    const screenWidth = vi.spyOn(window.screen, "availWidth", "get").mockReturnValue(1000);
    vi.spyOn(window.screen, "availHeight", "get").mockReturnValue(1200);
    const iconSettings = { ...settingsWith(grok), selectedAppearanceId: "app-icon", petScale: 150 };
    const sizes: Array<{ width: number; height: number }> = [];

    vi.useFakeTimers();
    setupTauriMock(
      (command, payload) => {
        if (command === "load_settings") return iconSettings;
        if (command === "get_previous_app") return { id: null, pid: null, name: "", title: "" };
        if (command === "plugin:window|current_monitor") return null;
        if (command === "plugin:window|set_size") {
          const args = payload as { value: { size: { width: number; height: number } } };
          sizes.push({ width: args.value.size.width, height: args.value.size.height });
        }
        return undefined;
      },
      { currentWindow: "pet", shouldMockEvents: true },
    );
    vi.resetModules();
    const { PetWindow } = await import("./PetWindow");
    const { container } = render(<PetWindow />);
    await elapse(0);

    const expectSize = (side: number) => {
      expect(sizes.at(-1)).toEqual({ width: side, height: side });
      const petWindow = container.querySelector<HTMLElement>(".pet-window")!;
      expect(petWindow.style.getPropertyValue("--pet-icon-size")).toBe(`${side - 4}px`);
    };

    expect(container.querySelector(".pet-window.app-icon")).not.toBeNull();
    expectSize(120);

    await act(async () => {
      await emit("settings-changed", { ...iconSettings, selectedAppearanceId: grok.id });
    });
    await loadPetImages();
    expect(shown(container).file).toBe("grok_idle.gif");
    expectSize(285);

    const enlarged = { ...grok, id: "pet-enlarged" };
    const enlargedSettings = { ...iconSettings, selectedAppearanceId: enlarged.id, petAssets: [grok, enlarged] };
    await act(async () => { await emit("settings-changed", enlargedSettings); });
    await loadPetImages();
    expectSize(570);

    screenWidth.mockReturnValue(800);
    await moveTo([100, 100]);
    expectSize(456);

    screenWidth.mockReturnValue(1000);
    await act(async () => {
      await emit("tauri://scale-change", { scaleFactor: 2, size: { width: 480, height: 480 } });
    });
    expectSize(570);

    // 同一形象收到基准偏好事件时立即缩放；换回同名的普通形象恢复自己的基准。
    const { persistPetBaseScale } = await import("../lib/petScale");
    await act(async () => {
      persistPetBaseScale(enlarged.id, 150);
    });
    expectSize(428);
    await act(async () => {
      await emit("settings-changed", { ...enlargedSettings, selectedAppearanceId: grok.id });
    });
    await loadPetImages();
    expectSize(285);

    await act(async () => {
      await emit("settings-changed", iconSettings);
    });
    expect(container.querySelector(".pet-window.app-icon")).not.toBeNull();
    expectSize(120);
  });
});

describe("桌宠：透明留白不占窗口面积", () => {
  function alphaShaped(animations = [grok.entry]): PetAsset {
    const bounds = { left: 24 / 96, top: 12 / 96, width: 48 / 96, height: 60 / 96 };
    return {
      ...grok,
      animations,
      actionBounds: Object.fromEntries(animations.map((entry) => [
        entry,
        { width: 96, height: 96, bounds },
      ])),
    };
  }

  function alphaImage() {
    vi.spyOn(HTMLImageElement.prototype, "naturalWidth", "get").mockReturnValue(96);
    vi.spyOn(HTMLImageElement.prototype, "naturalHeight", "get").mockReturnValue(96);
    vi.spyOn(HTMLImageElement.prototype, "complete", "get").mockReturnValue(true);
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return new DOMRect(parseFloat(this.style.left), parseFloat(this.style.top),
        parseFloat(this.style.width), parseFloat(this.style.height));
    });
    let bounds = { left: 24, top: 12, right: 72, bottom: 72 };
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      clearRect: vi.fn(), drawImage: vi.fn(), getImageData: () => {
        const data = new Uint8ClampedArray(96 * 96 * 4);
        for (let y = bounds.top; y < bounds.bottom; y++) {
          for (let x = bounds.left; x < bounds.right; x++) data[(y * 96 + x) * 4 + 3] = 255;
        }
        return { data };
      },
    } as unknown as CanvasRenderingContext2D);
    return (next: typeof bounds) => { bounds = next; };
  }

  it("图片窗口只包住 alpha 外框，动画采样不反复缩放或改变画图大小", async () => {
    const setBounds = alphaImage();
    const { container, size, sizes, position } = await renderPet(alphaShaped());
    await elapse(120);
    expect(size).toEqual({ width: 86, height: 106 });
    const image = shown(container).img;
    expect(image.style.width).toBe("156px");
    expect(image.style.height).toBe("156px");
    const stable = { ...position };
    const count = sizes.length;
    setBounds({ left: 26, top: 14, right: 70, bottom: 70 });
    await elapse(1000);
    expect(sizes).toHaveLength(count);
    expect(position).toEqual(stable);
    expect(size).toEqual({ width: 86, height: 106 });
  });

  it("新动作显示前已测量 alpha，不先退回整张画布把宠物裁出旧窗口", async () => {
    alphaImage();
    const { container, size, sizes, delay } = await renderPet(alphaShaped(grok.animations));
    await elapse(120);
    // 从已经收紧的旧窗口切换，load/decode 交接前就必须量好新图。
    expect(size).toEqual({ width: 86, height: 106 });
    const idle = shown(container).img;
    const style = { left: idle.style.left, top: idle.style.top };
    const count = sizes.length;

    await act(async () => click(container));
    await act(async () => { await vi.advanceTimersByTimeAsync(delay); });
    expect(shown(container).img).toBe(idle);
    await loadPetImages();

    const next = shown(container).img;
    expect(next).not.toBe(idle);
    expect({ left: next.style.left, top: next.style.top }).toEqual(style);
    expect({ left: idle.style.left, top: idle.style.top }).toEqual(style);
    expect(size).toEqual({ width: 86, height: 106 });
    await elapse(300);
    // 两个动作的可见外框相同，不应出现 160px 方窗/额外挪动。
    expect(sizes).toHaveLength(count);
  });

  it("WebM 首轮先用完整画布，完整结束后才收紧到所有帧的并集并缓存", async () => {
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLMediaElement.prototype, "currentTime", "get").mockReturnValue(.05);
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(96);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(96);
    Object.defineProperty(HTMLVideoElement.prototype, "requestVideoFrameCallback", {
      configurable: true,
      value: vi.fn(() => 1),
    });
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return new DOMRect(parseFloat(this.style.left), parseFloat(this.style.top),
        parseFloat(this.style.width), parseFloat(this.style.height));
    });
    const data = new Uint8ClampedArray(96 * 96 * 4);
    for (let y = 12; y < 72; y++) {
      for (let x = 24; x < 72; x++) data[(y * 96 + x) * 4 + 3] = 255;
    }
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      clearRect: vi.fn(), drawImage: vi.fn(), getImageData: () => ({ data }),
    } as unknown as CanvasRenderingContext2D);
    const entry = "idle.webm";
    const asset: PetAsset = {
      ...grok,
      entry,
      animations: [entry],
      layout: {
        baseWidth: 96,
        baseHeight: 96,
        anchorX: 48,
        anchorY: 96,
        frames: [{ entry, width: 96, height: 96, anchorX: 48, anchorY: 96 }],
      },
    };
    try {
      const { container, size } = await renderPet(asset);
      await loadPetVideos();
      await elapse(32);
      expect(size).toEqual({ width: 160, height: 160 });
      const media = shownVideo(container).media;
      await act(async () => { fireEvent.ended(media); });
      await elapse(0);
      const expected = cropPetPlacement(mediaPlacement(160, 96, 96)!,
        { left: .25, top: .125, width: .5, height: .625 });
      expect(size).toEqual({ width: expected.width, height: expected.height });
      expect(localStorage.getItem(`snapshot-pet-media-shapes:${asset.id}`)).toContain(entry);
    } finally {
      Reflect.deleteProperty(HTMLVideoElement.prototype, "requestVideoFrameCallback");
    }
  });

  it("完整外框已缓存在按住宠物时，鼠标抓点和松手位置仍然稳定", async () => {
    const setBounds = alphaImage();
    const { container, position, shifts } = await renderPet(alphaShaped());
    await elapse(120);
    const origin = { x: position.x - shifts.at(-1)!.x, y: position.y - shifts.at(-1)!.y };
    await startDrag(container);
    setBounds({ left: 12, top: 6, right: 84, bottom: 78 });
    await elapse(200);
    expect(position.x - shifts.at(-1)!.x).toBe(origin.x + 8);
    expect(position.y - shifts.at(-1)!.y).toBe(origin.y);
    await dragTo(130, 130);
    expect(position.x - shifts.at(-1)!.x).toBe(origin.x + 30);
    expect(position.y - shifts.at(-1)!.y).toBe(origin.y + 30);
    const dropped = { ...position };
    await endDrag();
    await elapse(500);
    expect(position).toEqual(dropped);
  });

  it("拖动中关闭窗口会移除指针监听，不再写入过期的位置", async () => {
    alphaImage();
    const { container, unmount, calls } = await renderPet({ ...grok, animations: [grok.entry] });
    await elapse(120);
    await startDrag(container);
    unmount();
    await elapse(0);
    calls.length = 0;
    await dragTo(200, 200);
    await endDrag();
    expect(calls).not.toContain("plugin:window|set_position");
  });
});

describe("桌宠：超出基准画布时把窗口撑大", () => {
  it("窗口包住当前画面，扣篮和叠化期间扩展，结束后缩回且脚留在原地", async () => {
    render(<style>{petStyles}</style>);
    const shortEdge = 340;
    const side = petWindowSize(shortEdge, 100, "pet");
    const idle = { entry: "gifs/idle.gif", width: 100, height: 100, anchorX: 50, anchorY: 90 };
    const dunk = { entry: "gifs/dunk.gif", width: 200, height: 180, anchorX: 60, anchorY: 170 };
    const layout: PetLayout = { baseWidth: 100, baseHeight: 100, anchorX: 50, anchorY: 90, frames: [idle, dunk] };
    const resting = petPlacement(side, layout, idle)!;
    const grown = petPlacement(side, layout, dunk)!;
    const origin = { x: 400, y: 300 };
    let position = { ...origin };
    const sizes: Array<{ width: number; height: number }> = [];
    const shifts: Array<{ x: number; y: number }> = [];

    vi.spyOn(window.screen, "availWidth", "get").mockReturnValue(shortEdge);
    vi.spyOn(window.screen, "availHeight", "get").mockReturnValue(800);

    vi.useFakeTimers();
    setupTauriMock(
      (command, payload) => {
        const args = (payload ?? {}) as {
          value?: { size?: { width: number; height: number }; position?: { x: number; y: number } };
          x?: number;
          y?: number;
        };
        if (command === "load_settings") {
          return settingsWith({
            id: "pet-leap",
            name: "leap",
            path: "",
            entry: idle.entry,
            animations: [idle.entry, dunk.entry],
            layout,
          });
        }
        if (command === "get_previous_app") return { id: null, pid: null, name: "", title: "" };
        if (command === "plugin:window|scale_factor") return 1;
        if (command === "plugin:window|outer_position") return position;
        if (command === "plugin:window|current_monitor") return null;
        if (command === "plugin:window|set_size" && args.value?.size) {
          sizes.push({ width: args.value.size.width, height: args.value.size.height });
        }
        if (command === "plugin:window|set_position" && args.value?.position) {
          position = { x: args.value.position.x, y: args.value.position.y };
        }
        if (command === "set_pet_frame_shift" && args.x != null && args.y != null) {
          shifts.push({ x: args.x, y: args.y });
        }
        return undefined;
      },
      { currentWindow: "pet", shouldMockEvents: true },
    );
    vi.resetModules();
    const { PetWindow, CLICK_DELAY_MS } = await import("./PetWindow");
    const { container } = render(<PetWindow />);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    await loadPetImages();

    const visible = () => {
      const frames = [...container.querySelectorAll<HTMLImageElement>("img.pet-framed")].filter((img) => !img.hidden);
      return frames.filter((img) => img.classList.contains("pet-current"));
    };
    const idleImage = visible()[0];
    expect(decodeURIComponent(idleImage.src)).toContain("idle.gif");
    expect(idleImage.style.left).toBe(`${resting.imageX}px`);
    expect(idleImage.style.top).toBe(`${resting.imageY}px`);
    expect(idleImage.style.width).toBe(`${resting.imageWidth}px`);
    expect(sizes.at(-1)).toEqual({ width: side, height: side });
    expect(shifts).toEqual([]);
    expect(container.querySelector(".pet-orb")).toBeNull();

    await act(async () => click(container));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(CLICK_DELAY_MS);
    });

    // 新动作还未准备好时，旧图、窗口大小和脚底位置都保留。
    expect(visible()[0]).toBe(idleImage);
    expect(sizes.at(-1)).toEqual({ width: side, height: side });
    expect(position).toEqual(origin);
    await loadPetImages();

    const dunkImage = visible()[0];
    expect(decodeURIComponent(dunkImage.src)).toContain("dunk.gif");
    expect(grown.width).toBeGreaterThan(side);
    expect(grown.shiftY).toBeLessThan(0);
    // jsdom 31 rounds serialised lengths (2.8999999999999986px -> 2.9px); compare numerically
    expect(parseFloat(dunkImage.style.left)).toBeCloseTo(grown.imageX - grown.shiftX, 6);
    expect(parseFloat(dunkImage.style.top)).toBeCloseTo(grown.imageY - grown.shiftY, 6);
    expect(parseFloat(dunkImage.style.width)).toBeCloseTo(grown.imageWidth, 6);
    expect(dunkImage.style.height).toBe(`${grown.imageHeight}px`);
    expect(getComputedStyle(dunkImage).opacity).toBe("1");
    expect(getComputedStyle(dunkImage).animation).toBe("none");
    expect(Number(getComputedStyle(idleImage).zIndex)).toBeGreaterThan(Number(getComputedStyle(dunkImage).zIndex));
    expect(sizes.at(-1)).toEqual({ width: grown.width, height: grown.height });
    expect(position).toEqual({ x: origin.x + grown.shiftX, y: origin.y + grown.shiftY });
    expect(shifts.at(-1)).toEqual({ x: grown.shiftX, y: grown.shiftY });
    const feetY = grown.imageY + dunk.anchorY * (grown.imageHeight / dunk.height);
    expect(position.y + (feetY - grown.shiftY)).toBeCloseTo(origin.y + resting.imageY + idle.anchorY * (resting.imageHeight / idle.height));

    await act(async () => {
      await vi.advanceTimersByTimeAsync(3000);
    });
    await loadPetImages();
    expect(decodeURIComponent(visible()[0].src)).toContain("idle.gif");
    // 旧的大动作仍在叠化，结束后才收回窗口。
    await elapse(180);
    expect(sizes.at(-1)).toEqual({ width: side, height: side });
    expect(position).toEqual(origin);
    expect(shifts.at(-1)).toEqual({ x: 0, y: 0 });
  });
});

// DSH clip names are adapted from the upstream configuration; see THIRD_PARTY_NOTICES.md.
const whale: PetAsset = {
  id: "renamed-companion", name: "任意显示名称", path: "local.zip", entry: "pack/待机呼吸休闲.webm",
  animations: [
    "待机呼吸休闲", "被鼠标拖拽悬空反馈", "点击回应-开心跃动", "点击回应-害羞惊讶",
    "东张西望", "螃蟹走路", "原地漂浮踏步", "原地左转奔跑", "悠闲哼歌", "原地专心玩魔方",
    "工作状态-忙碌点按", "工作状态-原地踱步张望", "工作状态-雀跃庆祝", "工作状态-垂头叹气冒汗",
    "余额-分文不剩", "碎碎念-发呆碎碎念",
  ].map((name) => `pack/${name}.webm`),
};
const loadedVideos = new WeakSet<HTMLVideoElement>();

async function loadPetVideos() {
  await act(async () => {
    for (const video of document.querySelectorAll<HTMLVideoElement>(".pet-window video")) {
      if (loadedVideos.has(video)) continue;
      loadedVideos.add(video);
      fireEvent.loadedData(video);
    }
  });
}

function shownVideo(container: HTMLElement) {
  const media = container.querySelector<HTMLVideoElement>("video.pet-current");
  if (!media) throw new Error("桌宠没有可见视频");
  return { media, file: decodeURIComponent(media.src).split("/").pop() };
}

async function renderWhale(overrides: Partial<Settings> = {}) {
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(2);
  vi.spyOn(HTMLMediaElement.prototype, "duration", "get").mockReturnValue(10);
  vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(640);
  vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(360);
  const view = await renderPet(whale, overrides);
  await loadPetVideos();
  return view;
}

describe("桌宠：DSH 动作交互", () => {
  it("收起时不加载视频，显示后可播放，再收起会卸载所有解码器", async () => {
    const { container } = await renderWhale({ petHidden: true });
    expect(container.querySelector("video")).toBeNull();
    await act(async () => { await emit("settings-changed", settingsWith(whale)); });
    await loadPetVideos();
    expect(container.querySelector("video")).not.toBeNull();
    await act(async () => { await emit("settings-changed", { ...settingsWith(whale), petHidden: true }); });
    expect(container.querySelector("video, canvas, .pet-window")).toBeNull();
  });

  it("透明视频的碰撞形变作用在可见合成画布，而不是隐藏的颜色解码器", async () => {
    const monitor = {
      name: "test", scaleFactor: 1,
      position: { x: 0, y: 0 }, size: { width: 1000, height: 800 },
      workArea: { position: { x: 0, y: 0 }, size: { width: 1000, height: 740 } },
    };
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLMediaElement.prototype, "duration", "get").mockReturnValue(10);
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(640);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(360);
    const { container } = await renderPet(whale, { petGravity: true }, { x: 300, y: 300 }, monitor);
    await loadPetVideos();
    const held = [...container.querySelectorAll<HTMLVideoElement>("video")]
      .find((media) => decodeURIComponent(media.src).endsWith("被鼠标拖拽悬空反馈.webm"))!;
    const canvas = document.createElement("canvas");
    container.querySelector(".pet-frames")!.append(canvas);
    const { registerPetAlpha } = await import("../lib/petVideoAlpha");
    const release = registerPetAlpha(held, canvas);
    const hiddenAnimate = vi.fn();
    let finished!: () => void;
    const visibleAnimate = vi.fn(() => ({ cancel: vi.fn(), finished: new Promise<void>((resolve) => { finished = resolve; }) }));
    Object.defineProperty(held, "animate", { configurable: true, value: hiddenAnimate });
    Object.defineProperty(canvas, "animate", { configurable: true, value: visibleAnimate });
    const pet = container.querySelector(".pet-window")!;
    try {
      await act(async () => {
        fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 300, screenY: 300, pointerId: 19 });
      });
      await act(async () => { await vi.advanceTimersByTimeAsync(16); });
      await act(async () => {
        fireEvent.pointerMove(window, { clientX: 10, clientY: 20, screenX: 140, screenY: 300, pointerId: 19 });
      });
      await act(async () => { await vi.advanceTimersByTimeAsync(16); });
      await act(async () => {
        fireEvent.pointerMove(window, { clientX: 0, clientY: 20, screenX: -40, screenY: 300, pointerId: 19 });
      });
      expect(visibleAnimate).toHaveBeenCalledTimes(1);
      expect(hiddenAnimate).not.toHaveBeenCalled();
      await act(async () => {
        finished();
        fireEvent.pointerUp(window, { pointerId: 19 });
      });
    } finally {
      release();
    }
  });

  it("新动作就绪前保持旧动作播放，交接时暂停旧视频而不是让它重新循环", async () => {
    const play = vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    const pause = vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    const { container } = await renderWhale();
    const idle = shownVideo(container).media;
    Object.defineProperty(idle, "paused", { configurable: true, value: false });
    idle.currentTime = 4.25;
    play.mockClear();
    pause.mockClear();

    await act(async () => click(container));
    await act(async () => { await vi.advanceTimersByTimeAsync(400); });
    expect(shownVideo(container).media).toBe(idle);
    expect(pause.mock.contexts).not.toContain(idle);
    await loadPetVideos();

    const next = shownVideo(container).media;
    expect(next).not.toBe(idle);
    expect(idle.classList.contains("pet-crossfade-out")).toBe(true);
    expect(pause.mock.contexts).toContain(idle);
    expect(idle.currentTime).toBe(4.25);
    expect(play.mock.contexts).toContain(next);
    await elapse(180);
    expect(idle.isConnected).toBe(false);
    expect(shownVideo(container).media).toBe(next);
  });

  it("一次性动作结束后等待下一动作时保留末帧，不改成循环重播首帧", async () => {
    const play = vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    const { container } = await renderWhale();
    await act(async () => click(container));
    await loadPetVideos();
    const action = shownVideo(container).media;
    expect(action.loop).toBe(false);
    action.currentTime = 10;
    play.mockClear();

    // Returning to idle creates a new, not-yet-decoded node. Until that node is
    // ready the completed action must stay on its last frame, not play again.
    await act(async () => { fireEvent.ended(action); });
    expect(shownVideo(container).media).toBe(action);
    expect(action.loop).toBe(false);
    expect(play.mock.contexts).not.toContain(action);
    expect(action.currentTime).toBe(10);
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
    expect(action.loop).toBe(false);
    expect(play.mock.contexts).not.toContain(action);
    await elapse(180);
    expect(action.isConnected).toBe(false);
  });

  it("单击立即选点击回应，首帧就位后自然平滑切入不附加果冻形变，并等真实 ended 才回待机", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0);
    const { container, calls, sizes } = await renderWhale();
    const restingSize = { ...sizes.at(-1)! };
    const idle = shownVideo(container).media;
    const idleAnimate = vi.fn();
    Object.defineProperty(idle, "animate", { configurable: true, value: idleAnimate });
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
    await act(async () => click(container));
    const incoming = [...container.querySelectorAll<HTMLVideoElement>("video")]
      .find((media) => decodeURIComponent(media.src).endsWith("点击回应-开心跃动.webm"))!;
    expect(incoming).toBeTruthy();
    const animate = vi.fn();
    Object.defineProperty(incoming, "animate", { configurable: true, value: animate });
    await loadPetVideos();
    expect(shownVideo(container).media).toBe(incoming);
    expect(incoming.loop).toBe(false);
    expect(animate).not.toHaveBeenCalled();
    expect(idleAnimate).not.toHaveBeenCalled();
    expect(sizes.at(-1)).toEqual(restingSize);
    await elapse(3500);
    expect(shownVideo(container).media).toBe(incoming);
    await act(async () => { fireEvent.ended(incoming); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
    expect(calls).not.toContain("show_launchpad");
  });

  it("拖动使用已预加载的悬空动作，松手回待机，不触发点击回应", async () => {
    const { container } = await renderWhale();
    const held = [...container.querySelectorAll<HTMLVideoElement>("video")]
      .find((media) => decodeURIComponent(media.src).endsWith("被鼠标拖拽悬空反馈.webm"))!;
    expect(held.hidden).toBe(true);
    await startDrag(container);
    expect(shownVideo(container).media).toBe(held);
    expect(held.loop).toBe(true);
    await dragTo(160, 100);
    await elapse(12_000);
    expect(shownVideo(container).media).toBe(held);
    await endDrag();
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
    expect(container.querySelectorAll('video[src*="%E7%82%B9%E5%87%BB"]')).toHaveLength(0);
  });

  it("macOS 快速拖动跨过 180ms 叠化且同步尺寸期间不会倒退回旧坐标，也不中途缩窗或重建待机视频", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => ({ ok: true, blob: async () => new Blob(["webm"], { type: "video/webm" }) })));
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLMediaElement.prototype, "duration", "get").mockReturnValue(10);
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(640);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(360);
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      clearRect: vi.fn(),
      drawImage: vi.fn(),
      getImageData: () => ({ data: new Uint8ClampedArray(640 * 360 * 4).fill(255) }),
      putImageData: vi.fn(),
    } as unknown as CanvasRenderingContext2D);
    try {
      let resolveBounds!: () => void;
      let delayNextBounds = false;
      const { container, calls, position, sizes } = await renderPet(
        whale,
        {},
        { x: 100, y: 100 },
        null,
        {},
        {
          userAgent: "Macintosh",
          commitBounds: () => {
            if (!delayNextBounds) return Promise.resolve();
            delayNextBounds = false;
            return new Promise<void>((resolve) => { resolveBounds = resolve; });
          },
        },
      );
      await loadPetVideos();
      const idle = shownVideo(container).media;
      const setBoundsBeforeDrag = calls.filter((c) => c === "set_pet_bounds").length;

      await startDrag(container, 100, 100);
      expect(shownVideo(container).media).not.toBe(idle);
      await dragTo(160, 100, 16);
      expect(position.x).toBeGreaterThanOrEqual(160);
      // 越过 180ms 叠化结束点继续快速拖动，待机节点保留且窗口外框不重设
      await dragTo(220, 100, 180);
      expect(idle.isConnected).toBe(true);
      expect(calls.filter((c) => c === "set_pet_bounds").length).toBe(setBoundsBeforeDrag);
      expect(position.x).toBeGreaterThanOrEqual(220);

      // 即使拖放触发异步尺寸更新，返回期间指针继续前进也不回跳旧位置
      const sizesCountBeforeDrop = sizes.length;
      delayNextBounds = true;
      await endDrag();
      expect(position.x).toBeGreaterThanOrEqual(220);
      await act(async () => { resolveBounds?.(); });
      await elapse(200);
      expect(position.x).toBeGreaterThanOrEqual(220);
      expect(sizes.length).toBeGreaterThanOrEqual(sizesCountBeforeDrop);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("macOS 拖动中若异步 setPetBounds 延迟返回，窗口坐标使用最新指针位置而不被旧 outerPosition 拉回", async () => {
    const idle = { entry: "gifs/idle.gif", width: 100, height: 100, anchorX: 50, anchorY: 90 };
    const walkRight = { entry: "gifs/walk_right.gif", width: 160, height: 120, anchorX: 50, anchorY: 90 };
    const layout: PetLayout = { baseWidth: 100, baseHeight: 100, anchorX: 50, anchorY: 90, frames: [idle, walkRight] };
    let resolveBounds!: () => void;
    let holdBounds = false;
    const { container, position } = await renderPet(
      { ...grok, entry: idle.entry, animations: [idle.entry, walkRight.entry], layout },
      {},
      { x: 100, y: 100 },
      null,
      {},
      {
        userAgent: "Macintosh",
        commitBounds: () => {
          if (!holdBounds) return Promise.resolve();
          holdBounds = false;
          return new Promise<void>((resolve) => { resolveBounds = resolve; });
        },
      },
    );

    await startDrag(container, 100, 100);
    holdBounds = true;
    await dragTo(150, 100, 16);
    const xAfterMove1 = position.x;
    // 在 set_pet_bounds 还在飞时鼠标又迅速拖出 120px
    await dragTo(270, 100, 16);
    expect(position.x).toBeGreaterThan(xAfterMove1);
    await act(async () => { resolveBounds?.(); });
    await elapse(16);
    expect(position.x).toBeGreaterThanOrEqual(270);
    await endDrag();
  });

  it("连续点击能重播且避免连抽，上一段迟到的 ended 不会掐断新动作", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0);
    const { container, delay } = await renderWhale();
    await act(async () => click(container));
    await loadPetVideos();
    const first = shownVideo(container).media;
    await elapse(delay);
    await act(async () => click(container));
    await loadPetVideos();
    const second = shownVideo(container).media;
    expect(shownVideo(container).file).toBe("点击回应-害羞惊讶.webm");
    await act(async () => { fireEvent.ended(first); });
    expect(shownVideo(container).media).toBe(second);
    await act(async () => { fireEvent.ended(second); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
  });

  it("工作状态可被点击暂时打断，播完和拖拽松手后都恢复当前状态", async () => {
    const { container } = await renderWhale();
    await act(async () => { await emit("recording-changed", { phase: "recording", target: "Test", startedAt: 1 }); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("工作状态-忙碌点按.webm");
    expect(shownVideo(container).media.loop).toBe(true);
    await act(async () => click(container));
    await loadPetVideos();
    const clicked = shownVideo(container);
    expect(clicked.file).toMatch(/^点击回应-/);
    await act(async () => { fireEvent.ended(clicked.media); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("工作状态-忙碌点按.webm");
    await startDrag(container);
    expect(shownVideo(container).file).toBe("被鼠标拖拽悬空反馈.webm");
    await endDrag();
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("工作状态-忙碌点按.webm");
  });

  it("成功/失败反馈播完恢复持续状态，专用动作不会混入普通点击", async () => {
    const { container } = await renderWhale({ shortcutsPaused: true });
    expect(shownVideo(container).file).toBe("工作状态-原地踱步张望.webm");
    for (const [event, expected] of [
      ["capture.success", "工作状态-雀跃庆祝.webm"],
      ["capture.failure", "工作状态-垂头叹气冒汗.webm"],
    ]) {
      await act(async () => { await emit("pet-event", event); });
      await loadPetVideos();
      expect(shownVideo(container).file).toBe(expected);
      expect(shownVideo(container).media.loop).toBe(false);
      await act(async () => { fireEvent.ended(shownVideo(container).media); });
      await loadPetVideos();
      expect(shownVideo(container).file).toBe("工作状态-原地踱步张望.webm");
    }
  });

  it("新动作加载失败能回到待机，切到其它角色后忽略旧视频的回调", async () => {
    const { container } = await renderWhale();
    await act(async () => click(container));
    const broken = [...container.querySelectorAll<HTMLVideoElement>("video")]
      .find((media) => decodeURIComponent(media.src).includes("点击回应-"))!;
    await act(async () => { fireEvent.error(broken); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
    await act(async () => { await emit("settings-changed", settingsWith(grok)); });
    await loadPetImages();
    await act(async () => { fireEvent.ended(broken); });
    expect(shown(container).file).toBe("grok_idle.gif");
    await elapse(8000);
    expect(shown(container).file).toBe("grok_idle.gif");
  });

  it("保留双击打开启动台，取消第一下正在播放的回应", async () => {
    const { container, calls } = await renderWhale();
    await act(async () => click(container));
    await loadPetVideos();
    await elapse(100);
    await act(async () => click(container));
    await loadPetVideos();
    expect(calls.filter((command) => command === "show_launchpad")).toHaveLength(1);
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
  });

  it("随机动作只从分类池抽取，播完先回一轮待机再接下一段，关闭开关后恢复待机", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0.9);
    const { container } = await renderWhale({ petRandomActions: true });
    expect(shownVideo(container).file).toBe("原地专心玩魔方.webm");
    const first = shownVideo(container).media;
    await elapse(3500);
    expect(shownVideo(container).media).toBe(first);
    await act(async () => { fireEvent.ended(first); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
    expect(shownVideo(container).media.loop).toBe(false);
    await elapse(20);
    await act(async () => { fireEvent.ended(shownVideo(container).media); });
    await elapse(20);
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("原地专心玩魔方.webm");

    await act(async () => { await emit("settings-changed", { ...settingsWith(whale), petRandomActions: false }); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
    const idle = shownVideo(container).media;
    await elapse(30_000);
    expect(shownVideo(container).media).toBe(idle);
    expect(idle.loop).toBe(true);
  });

  it("转身片完整播完才翻转朝向，点击和拖拽沿用新的朝向", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0.65);
    const { container } = await renderWhale({ petRandomActions: true });
    expect(shownVideo(container).file).toBe("东张西望.webm");
    expect(shownVideo(container).media.classList.contains("pet-flip")).toBe(false);
    await elapse(3500);
    expect(shownVideo(container).media.classList.contains("pet-flip")).toBe(false);
    await act(async () => { fireEvent.ended(shownVideo(container).media); });
    await loadPetVideos();
    expect(shownVideo(container).media.classList.contains("pet-flip")).toBe(true);
    await act(async () => click(container));
    await loadPetVideos();
    expect(shownVideo(container).file).toMatch(/^点击回应-/);
    expect(shownVideo(container).media.classList.contains("pet-flip")).toBe(true);
    await startDrag(container);
    expect(shownVideo(container).file).toBe("被鼠标拖拽悬空反馈.webm");
    expect(shownVideo(container).media.classList.contains("pet-flip")).toBe(true);
    await endDrag();
  });

  it("右键只打开快捷菜单，保留当前自动动作及进度，播完后动作链继续", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0.9);
    const { container, calls } = await renderWhale({ petRandomActions: true });
    expect(shownVideo(container).file).toBe("原地专心玩魔方.webm");
    const current = shownVideo(container).media;
    current.currentTime = 4.25;
    await act(async () => {
      fireEvent.pointerDown(container.querySelector(".pet-window")!, { button: 2 });
      fireEvent.contextMenu(container.querySelector(".pet-window")!, { screenX: 300, screenY: 400 });
    });
    await loadPetVideos();
    expect(calls.filter((command) => command === "show_quick_menu")).toHaveLength(1);
    expect(shownVideo(container).media).toBe(current);
    expect(current.currentTime).toBe(4.25);
    expect(current.loop).toBe(false);
    await act(async () => { fireEvent.ended(current); });
    await elapse(20);
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
    expect(shownVideo(container).media.loop).toBe(false);
    await act(async () => { fireEvent.ended(shownVideo(container).media); });
    await elapse(20);
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("原地专心玩魔方.webm");
  });

  it("右键不打断正在播放的点击回应，回应完成后照常回待机", async () => {
    const { container } = await renderWhale();
    await act(async () => click(container));
    await loadPetVideos();
    const current = shownVideo(container).media;
    current.currentTime = 3;
    await act(async () => { fireEvent.contextMenu(container.querySelector(".pet-window")!); });
    await loadPetVideos();
    expect(shownVideo(container).media).toBe(current);
    expect(current.currentTime).toBe(3);
    expect(current.loop).toBe(false);
    await act(async () => { fireEvent.ended(current); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
  });

  it("右键不清除一次性反馈，反馈结束后仍恢复持续状态", async () => {
    const { container } = await renderWhale({ shortcutsPaused: true });
    await act(async () => { await emit("pet-event", "capture.success"); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("工作状态-雀跃庆祝.webm");
    const current = shownVideo(container).media;
    current.currentTime = 6;
    await act(async () => { fireEvent.contextMenu(container.querySelector(".pet-window")!); });
    await loadPetVideos();
    expect(shownVideo(container).media).toBe(current);
    expect(current.currentTime).toBe(6);
    await act(async () => { fireEvent.ended(current); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("工作状态-原地踱步张望.webm");
  });

  it("普通 GIF 角色右键时也保留当前随机动作的节点和正常收尾", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0.9);
    const { container, calls } = await renderPet(grok, { petRandomActions: true });
    await elapse(6600);
    expect(shown(container).file).toBe("grok_wave.gif");
    const current = shown(container).img;
    await act(async () => { fireEvent.contextMenu(container.querySelector(".pet-window")!); });
    await loadPetImages();
    expect(calls).toContain("show_quick_menu");
    expect(shown(container).img).toBe(current);
    await elapse(3000);
    expect(shown(container).file).toBe("grok_idle.gif");
  });

  it("大肥鱼支持双击哄睡、睡中拖拽保睡姿、屏蔽事件打扰，并由单击叫醒", async () => {
    const sleepWhale: PetAsset = {
      ...whale,
      animations: [
        ...whale.animations,
        "pack/睡觉-开始.webm",
        "pack/睡觉-循环.webm",
        "pack/睡觉-起来.webm",
      ],
    };
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLMediaElement.prototype, "duration", "get").mockReturnValue(10);
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(640);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(360);
    const { container, calls } = await renderPet(sleepWhale, { petRandomActions: true });
    await loadPetVideos();

    // 200ms 内快速双击且不拖拽 => 进入哄睡阶段
    await act(async () => click(container));
    await elapse(60);
    await act(async () => click(container));
    await loadPetVideos();
    expect(calls).not.toContain("show_launchpad");
    expect(shownVideo(container).file).toBe("睡觉-开始.webm");
    expect(shownVideo(container).media.loop).toBe(false);

    // 入睡过渡播完 => 自动切入无限睡眠循环
    await act(async () => { fireEvent.ended(shownVideo(container).media); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("睡觉-循环.webm");
    expect(shownVideo(container).media.loop).toBe(true);

    // 睡眠中自主随机动作与截图事件均被屏蔽，拖动窗口保持睡姿不播悬空反馈
    vi.spyOn(Math, "random").mockReturnValue(0.9);
    await elapse(10_000);
    expect(shownVideo(container).file).toBe("睡觉-循环.webm");
    await act(async () => { await emit("pet-event", "capture.success"); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("睡觉-循环.webm");
    await startDrag(container, 100, 100);
    expect(shownVideo(container).file).toBe("睡觉-循环.webm");
    await endDrag();
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("睡觉-循环.webm");

    // 睡着时单击 => 播放叫醒过渡，播完自动恢复随机动作链
    await elapse(300);
    await act(async () => click(container));
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("睡觉-起来.webm");
    expect(shownVideo(container).media.loop).toBe(false);
    await act(async () => { fireEvent.ended(shownVideo(container).media); });
    await elapse(20);
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
    expect(shownVideo(container).media.loop).toBe(false);
    await act(async () => { fireEvent.ended(shownVideo(container).media); });
    await elapse(20);
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("原地专心玩魔方.webm");
  });

  it("大肥鱼支持双击按住回拉触发弹弓反向发射", async () => {
    const { container, position } = await renderWhale({ petGravity: true });
    const initialX = position.x;
    const pet = container.querySelector(".pet-window")!;

    // 第一下点按松开，第二下 80ms 内按住并向左侧（screenX 100 -> 40）回拉松手，应朝右侧弹射（x 增大）
    await act(async () => click(container));
    await elapse(80);
    await act(async () => {
      fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 200, screenY: 200, pointerId: 2 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 5, clientY: 20, screenX: 120, screenY: 200, pointerId: 2 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(20); });
    const pulledX = position.x;
    await act(async () => {
      fireEvent.pointerUp(window, { pointerId: 2 });
    });
    await elapse(180);
    expect(position.x).toBeGreaterThan(pulledX);
    expect(position.x).toBeGreaterThan(initialX);
  });

  it("应用图标支持自由走动与拖拽迈步动效，甩出碰壁触发果冻受击形变", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0.85);
    const monitor = {
      name: "test", scaleFactor: 1,
      position: { x: 0, y: 0 }, size: { width: 1000, height: 800 },
      workArea: { position: { x: 0, y: 0 }, size: { width: 1000, height: 740 } },
    };
    const { container, position } = await renderPet(
      grok,
      { selectedAppearanceId: "app-icon", petWander: true, petGravity: false },
      { x: 300, y: 300 },
      monitor,
    );
    const actor = container.querySelector<HTMLElement>(".pet-icon-actor")!;
    expect(actor).not.toBeNull();

    await elapse(7200);
    expect(position.x !== 300 || position.y !== 300).toBe(true);
    expect(actor.classList.contains("is-walking")).toBe(true);

    const animate = vi.fn(() => ({ cancel: vi.fn(), finished: Promise.resolve() } as unknown as Animation));
    Object.defineProperty(actor, "animate", { configurable: true, value: animate });
    const pet = container.querySelector(".pet-window")!;
    await act(async () => {
      fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 300, screenY: 300, pointerId: 5 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 50, clientY: 20, screenX: 450, screenY: 300, pointerId: 5 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 90, clientY: 20, screenX: 700, screenY: 300, pointerId: 5 });
    });
    await act(async () => {
      fireEvent.pointerUp(window, { pointerId: 5 });
    });
    await elapse(600);
    expect(animate).toHaveBeenCalled();
  });

  it("素材库 GIF 角色与大肥鱼在甩出撞墙瞬间分别触发各自专属受击动作", async () => {
    const monitor = {
      name: "test", scaleFactor: 1,
      position: { x: 0, y: 0 }, size: { width: 1000, height: 800 },
      workArea: { position: { x: 0, y: 0 }, size: { width: 1000, height: 740 } },
    };
    const hitGrok: PetAsset = {
      ...grok,
      animations: [...grok.animations, "gifs/grok_hurt.gif"],
    };
    const { container } = await renderPet(hitGrok, { petGravity: true }, { x: 600, y: 300 }, monitor, { "gifs/grok_hurt.gif": 1200 });
    const pet = container.querySelector(".pet-window")!;
    await act(async () => {
      fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 600, screenY: 300, pointerId: 7 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 50, clientY: 20, screenX: 720, screenY: 300, pointerId: 7 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 90, clientY: 20, screenX: 820, screenY: 300, pointerId: 7 });
    });
    await act(async () => {
      fireEvent.pointerUp(window, { pointerId: 7 });
    });
    await elapse(240);
    expect(shown(container).file).toBe("grok_hurt.gif");
    await elapse(2400);
    expect(shown(container).file).toBe("grok_idle.gif");

    // 切换为含受击片段的大肥鱼，撞右墙时播放「被吓一跳.webm」，结束后回到待机呼吸
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLMediaElement.prototype, "duration", "get").mockReturnValue(6);
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(640);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(360);
    const hitWhale: PetAsset = {
      ...whale,
      animations: [...whale.animations, "pack/被吓一跳.webm"],
    };
    await act(async () => {
      await emit("settings-changed", { ...settingsWith(hitWhale), petGravity: true });
    });
    await loadPetVideos();
    await act(async () => {
      fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 500, screenY: 300, pointerId: 8 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 50, clientY: 20, screenX: 650, screenY: 300, pointerId: 8 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 90, clientY: 20, screenX: 780, screenY: 300, pointerId: 8 });
    });
    await act(async () => {
      fireEvent.pointerUp(window, { pointerId: 8 });
    });
    await elapse(240);
    await loadPetVideos();
    expect([
      "__builtin_hit__:碰撞回应-摔倒拍拍灰.webm",
      "__builtin_hit__:碰撞回应-摔倒摸摸头.webm",
    ]).toContain(shownVideo(container).file);
    await act(async () => { fireEvent.ended(shownVideo(container).media); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
  });

  it("高处重力砸地与按住猛撞边缘均可触发素材库 capture.failure 兜底与大肥鱼旧版 pet.json 受击反馈", async () => {
    const monitor = {
      name: "test", scaleFactor: 1,
      position: { x: 0, y: 0 }, size: { width: 1000, height: 800 },
      workArea: { position: { x: 0, y: 0 }, size: { width: 1000, height: 740 } },
    };
    const makimaLike: PetAsset = {
      ...grok,
      animations: [...grok.animations, "gifs/feedback_failure.gif"],
      eventActions: { "capture.failure": "gifs/feedback_failure.gif" },
    };
    // 初始在高处 (y=40)，开启重力自由落体砸向地面 (y=580) 触发受击反馈
    const { container } = await renderPet(makimaLike, { petGravity: true }, { x: 300, y: 40 }, monitor, { "gifs/feedback_failure.gif": 900 });
    await elapse(700);
    expect(shown(container).file).toBe("feedback_failure.gif");
    await elapse(1000);
    expect(shown(container).file).toBe("grok_idle.gif");

    // 按住鼠标直接猛撞左墙也触发受击反馈
    const pet = container.querySelector(".pet-window")!;
    await act(async () => {
      fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 300, screenY: 580, pointerId: 9 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 10, clientY: 20, screenX: 150, screenY: 580, pointerId: 9 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 0, clientY: 20, screenX: -80, screenY: 580, pointerId: 9 });
    });
    await elapse(32);
    expect(shown(container).file).toBe("feedback_failure.gif");
    expect(container.querySelector(".pet-impact-fx")).toBeNull();
    await act(async () => {
      fireEvent.pointerUp(window, { pointerId: 9 });
    });
  });

  it("常驻底部或侧边时微移、贴底横拖或尺寸校准绝不误触发受击动作，应用图标真实猛撞仍展示受击表情", async () => {
    const monitor = {
      name: "test", scaleFactor: 1,
      position: { x: 0, y: 0 }, size: { width: 1000, height: 800 },
      workArea: { position: { x: 0, y: 0 }, size: { width: 1000, height: 740 } },
    };
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(640);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(360);

    // 大肥鱼初始即常驻在底部 (y=580)，开启重力也不应触发坠地受击，贴底横向快拖也不应触发地板碰撞
    const { container } = await renderPet(whale, { petGravity: true }, { x: 300, y: 580 }, monitor);
    await loadPetVideos();
    const pet = container.querySelector(".pet-window")!;
    await elapse(400);
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");

    await act(async () => {
      fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 300, screenY: 580, pointerId: 11 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 40, clientY: 16, screenX: 420, screenY: 572, pointerId: 11 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 60, clientY: 22, screenX: 430, screenY: 586, pointerId: 11 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(200); });
    await act(async () => {
      fireEvent.pointerUp(window, { pointerId: 11 });
    });
    await elapse(240);
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");

    // 应用图标模式从屏幕中部真实猛撞右墙时展示面部受击表情并在恢复期后退去
    await act(async () => {
      await emit("settings-changed", { ...settingsWith(whale), selectedAppearanceId: "app-icon", petGravity: true });
    });
    await elapse(20);
    await act(async () => {
      fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 200, screenY: 580, pointerId: 12 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 40, clientY: 20, screenX: 550, screenY: 580, pointerId: 12 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 80, clientY: 20, screenX: 1150, screenY: 580, pointerId: 12 });
    });
    await elapse(20);
    await act(async () => {
      fireEvent.pointerUp(window, { pointerId: 12 });
    });
    const iconFace = container.querySelector<HTMLElement>(".pet-icon-face");
    expect(iconFace?.hidden).toBe(false);
    expect(pet.getAttribute("data-hurt-character")).toBe("app-icon");
    await elapse(2700);
    expect(iconFace?.hidden).toBe(true);
  });

  it("处于画面边界没被反弹（拖撞边界后原地停留松手）时，碰撞动作 loop 为 false，播完一轮即回待机绝不重复循环", async () => {
    const monitor = {
      name: "test", scaleFactor: 1,
      position: { x: 0, y: 0 }, size: { width: 1000, height: 800 },
      workArea: { position: { x: 0, y: 0 }, size: { width: 1000, height: 740 } },
    };
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(640);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(360);

    const { container } = await renderPet(whale, { petGravity: true }, { x: 300, y: 300 }, monitor);
    await loadPetVideos();
    const pet = container.querySelector(".pet-window")!;

    // 拖向左侧画面边界猛撞触发碰撞动作，随后在边界原地停留并松手（不产生反弹抛射）
    await act(async () => {
      fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 300, screenY: 300, pointerId: 21 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 10, clientY: 20, screenX: 140, screenY: 300, pointerId: 21 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 0, clientY: 20, screenX: -40, screenY: 300, pointerId: 21 });
    });
    await loadPetVideos();
    // 按住贴紧边界期间，碰撞视频也绝不能开启 loop，且必须走 media 协议而非静态资源
    const firstHitFile = shownVideo(container).file;
    expect([
      "__builtin_hit__:碰撞回应-摔倒拍拍灰.webm",
      "__builtin_hit__:碰撞回应-摔倒摸摸头.webm",
    ]).toContain(firstHitFile);
    expect(shownVideo(container).media.src).toMatch(/^(?:media:\/\/|http:\/\/media\.localhost\/)/);
    expect(shownVideo(container).media.src).not.toContain("/assets/");
    expect(shownVideo(container).media.loop).toBe(false);

    // 在边界停稳 250ms 后松手（无反弹速度，且重力下落滑到底角也不应二次重播受击动作）
    await elapse(250);
    await act(async () => {
      fireEvent.pointerUp(window, { pointerId: 21 });
    });
    await elapse(600);
    await loadPetVideos();
    const activeHit = shownVideo(container);
    expect(activeHit.file).toBe(firstHitFile);
    expect(activeHit.media.loop).toBe(false);

    // 播放完这一轮立即回到待机呼吸，不再重复播放第二轮
    await act(async () => { fireEvent.ended(activeHit.media); });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
  });

  it("16:9 宽透明画布伴侣在频繁窗口移动与向左甩出时，直至角色本体真正触及左屏幕边缘才反弹", async () => {
    const monitor = {
      name: "test", scaleFactor: 2,
      position: { x: 0, y: 0 }, size: { width: 2000, height: 1600 },
      workArea: { position: { x: 0, y: 0 }, size: { width: 2000, height: 1480 } },
    };
    vi.spyOn(window.screen, "availWidth", "get").mockReturnValue(1000);
    vi.spyOn(window.screen, "availHeight", "get").mockReturnValue(800);
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("pet-framed")
        ? new DOMRect(parseFloat(this.style.left), parseFloat(this.style.top), parseFloat(this.style.width), parseFloat(this.style.height))
        : new DOMRect(0, 0, 152, 152);
    });
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(160);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(90);
    // 角色仅占宽画布中间 [0.30 .. 0.70]，左右各有 30% 透明留白（且尚未播完一轮写入缓存）
    const data = new Uint8ClampedArray(160 * 90 * 4);
    for (let y = 15; y < 82; y += 1) {
      for (let x = 48; x < 112; x += 1) data[(y * 160 + x) * 4 + 3] = 255;
    }
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      clearRect: vi.fn(), drawImage: vi.fn(), getImageData: () => ({ data }),
    } as unknown as CanvasRenderingContext2D);

    const visitedX: number[] = [];
    const { container, position } = await renderPet(whale, { petGravity: false }, { x: 400, y: 500 }, monitor, {}, {
      scale: 2,
      size: { width: 304, height: 304 },
    });
    await loadPetVideos();
    await elapse(32);

    // 模拟真实原生窗口在移动时连续发出 tauri://move 事件，验证不会把已扫描的可见外框冲回整张 16:9 画布
    await act(async () => {
      await emit("tauri://move", { x: 398, y: 500 });
    });
    await elapse(16);

    const pet = container.querySelector(".pet-window")!;
    await act(async () => {
      fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 250, screenY: 250, pointerId: 31 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 12, clientY: 20, screenX: 210, screenY: 250, pointerId: 31 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 2, clientY: 20, screenX: 130, screenY: 250, pointerId: 31 });
    });
    await act(async () => {
      fireEvent.pointerUp(window, { pointerId: 31 });
    });

    for (let i = 0; i < 20; i += 1) {
      await elapse(16);
      visitedX.push(position.x);
    }
    const minWindowX = Math.min(...visitedX);
    // 窗口左侧约有 ~45 逻辑像素（~90 物理像素）透明留白，窗口 x 必须深入负坐标让角色本体贴到 x=0 才反弹
    expect(minWindowX).toBeLessThan(-60);
    expect(position.x).toBeGreaterThan(minWindowX);
  });

  it("悬浮应用图标模式在上一个应用直接关闭后立即清空旧图标并回退占位图标", async () => {
    const { container } = await renderPet(grok, { selectedAppearanceId: "app-icon" });
    const root = container.querySelector<HTMLElement>(".pet-window.app-icon");
    expect(root).not.toBeNull();
    expect(container.querySelector(".pet-icon-actor img")).toBeNull();
    expect(container.querySelector(".pet-icon-actor svg")).not.toBeNull();

    await act(async () => {
      await emit("previous-app-changed", {
        id: 101,
        pid: 4321,
        name: "Preview",
        title: "design.pdf",
      });
    });

    const activeIcon = container.querySelector<HTMLImageElement>(".pet-icon-actor img");
    expect(activeIcon).not.toBeNull();
    expect(decodeURIComponent(activeIcon?.src ?? "")).toContain("/icon/4321/");
    expect(root?.getAttribute("title")).toBe("Preview");

    await act(async () => {
      await emit("previous-app-changed", {
        id: null,
        pid: null,
        name: "等待切换应用",
        title: "",
      });
    });

    expect(container.querySelector(".pet-icon-actor img")).toBeNull();
    expect(container.querySelector(".pet-icon-actor svg")).not.toBeNull();
    expect(root?.getAttribute("title")).toBe("等待切换应用");
  });

  it("按下鼠标瞬间不把一次性动作改回 loop 也不提前切回待机，松手时一次性丝滑切入下一动作", async () => {
    vi.spyOn(Math, "random").mockReturnValue(0);
    const play = vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    const { container, delay } = await renderWhale({ petRandomActions: true });
    const pet = container.querySelector(".pet-window")!;

    // 先点进第一段点击回应动作并推进到接近末帧
    await act(async () => click(container));
    await loadPetVideos();
    const firstClick = shownVideo(container).media;
    expect(shownVideo(container).file).toBe("点击回应-开心跃动.webm");
    expect(firstClick.loop).toBe(false);
    firstClick.currentTime = 9.8;
    await elapse(delay);
    play.mockClear();

    // 第二次点击先按下按住 120ms：不应把 firstClick.loop 翻回 true，不应重播首帧，也不应提前切回待机
    await act(async () => {
      fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 200, screenY: 200, pointerId: 41 });
    });
    await elapse(120);
    expect(shownVideo(container).media).toBe(firstClick);
    expect(firstClick.loop).toBe(false);
    expect(firstClick.currentTime).toBe(9.8);
    expect(play.mock.contexts).not.toContain(firstClick);
    expect(shownVideo(container).file).toBe("点击回应-开心跃动.webm");

    // 松开鼠标才一次性切入下一段点击回应动作
    await act(async () => {
      fireEvent.pointerUp(window, { pointerId: 41 });
    });
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("点击回应-害羞惊讶.webm");
    expect(shownVideo(container).media.loop).toBe(false);
    expect(firstClick.loop).toBe(false);
  });

  it("后台预加载的受击视频解码失败时，撞墙不会卡死在坏帧并推进下一轮预加载", async () => {
    const monitor = {
      name: "test", scaleFactor: 1,
      position: { x: 0, y: 0 }, size: { width: 1000, height: 800 },
      workArea: { position: { x: 0, y: 0 }, size: { width: 1000, height: 740 } },
    };
    vi.spyOn(Math, "random").mockReturnValue(0);
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(640);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(360);

    const { container } = await renderPet(whale, { petGravity: true }, { x: 300, y: 300 }, monitor);
    await loadPetVideos();
    const pet = container.querySelector(".pet-window")!;
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");

    // 模拟后台隐藏预加载的受击视频在碰撞前发生解码错误
    const hitVideos = () => [...container.querySelectorAll<HTMLVideoElement>("video")]
      .filter((v) => v.hidden && decodeURIComponent(v.src).includes("__builtin_hit__"));
    expect(hitVideos().length).toBeGreaterThan(0);
    await act(async () => {
      for (const hiddenHit of hitVideos()) fireEvent.error(hiddenHit);
    });
    expect(hitVideos().length).toBe(0);

    // 高速向左拖拽撞击左边界并停稳松手：不应卡死在已失败的受击帧，松手回待机且立即刷新下一轮预加载受击片
    await act(async () => {
      fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 300, screenY: 300, pointerId: 51 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 10, clientY: 20, screenX: 140, screenY: 300, pointerId: 51 });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(16); });
    await act(async () => {
      fireEvent.pointerMove(window, { clientX: 0, clientY: 20, screenX: -40, screenY: 300, pointerId: 51 });
    });
    await elapse(250);
    await act(async () => {
      fireEvent.pointerUp(window, { pointerId: 51 });
    });
    await elapse(120);
    await loadPetVideos();
    expect(shownVideo(container).file).toBe("待机呼吸休闲.webm");
    expect(hitVideos().length).toBeGreaterThan(0);
  });

  it("macOS 拖拽往外甩大肥鱼时复用已挂载视频解码器，且异步 setPetBounds 不会把飞行中的肥鱼拽回旧坐标", async () => {
    const monitor = {
      name: "test", scaleFactor: 2,
      position: { x: 0, y: 0 }, size: { width: 2400, height: 1600 },
      workArea: { position: { x: 0, y: 0 }, size: { width: 2400, height: 1480 } },
    };
    vi.stubGlobal("fetch", vi.fn(async () => ({ ok: true, blob: async () => new Blob(["webm"], { type: "video/webm" }) })));
    vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, "readyState", "get").mockReturnValue(2);
    vi.spyOn(HTMLMediaElement.prototype, "duration", "get").mockReturnValue(6);
    vi.spyOn(HTMLVideoElement.prototype, "videoWidth", "get").mockReturnValue(640);
    vi.spyOn(HTMLVideoElement.prototype, "videoHeight", "get").mockReturnValue(360);
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      clearRect: vi.fn(),
      drawImage: vi.fn(),
      putImageData: vi.fn(),
      getImageData: () => ({ data: new Uint8ClampedArray(640 * 360 * 4).fill(255) }),
    } as unknown as CanvasRenderingContext2D);

    let holdNextBounds = false;
    let resolveDelayedBounds: (() => void) | undefined;
    try {
      const { container, position } = await renderPet(
        whale,
        { petGravity: false },
        { x: 300, y: 400 },
        monitor,
        {},
        {
          userAgent: "Macintosh",
          scale: 2,
          commitBounds: () => {
            if (!holdNextBounds) return Promise.resolve();
            holdNextBounds = false;
            return new Promise<void>((resolve) => { resolveDelayedBounds = resolve; });
          },
        },
      );
      await loadPetVideos();

      // 先点击一次让 actionPulse > 0，再等回应播完回待机，复现真实使用后的拖拽状态
      const initialIdle = shownVideo(container).media;
      await act(async () => click(container));
      await elapse(20);
      await loadPetVideos();
      const clickedVideo = shownVideo(container).media;
      expect(clickedVideo).not.toBe(initialIdle);
      await act(async () => { fireEvent.ended(clickedVideo); });
      await elapse(20);
      await loadPetVideos();
      await elapse(200);

      const idleVideoBefore = shownVideo(container).media;
      expect(idleVideoBefore).not.toBe(clickedVideo);
      expect(idleVideoBefore.classList.contains("pet-flip")).toBe(false);
      const preloadedOtherVideos = [...container.querySelectorAll<HTMLVideoElement>("video.pet-alpha-colour")]
        .filter((v) => v !== idleVideoBefore);
      const totalVideosBefore = container.querySelectorAll("video").length;

      // 从面向左（默认）快速向右拖拽并大力甩出（触发朝向翻转为朝右）
      const pet = container.querySelector(".pet-window")!;
      await act(async () => {
        fireEvent.pointerDown(pet, { button: 0, clientX: 20, clientY: 20, screenX: 200, screenY: 250, pointerId: 77 });
      });
      await act(async () => { await vi.advanceTimersByTimeAsync(16); });
      await act(async () => {
        fireEvent.pointerMove(window, { clientX: 60, clientY: 20, screenX: 310, screenY: 250, pointerId: 77 });
      });
      await loadPetVideos();
      expect(shownVideo(container).media).not.toBe(idleVideoBefore);
      await act(async () => { await vi.advanceTimersByTimeAsync(16); });
      await act(async () => {
        fireEvent.pointerMove(window, { clientX: 150, clientY: 20, screenX: 470, screenY: 250, pointerId: 77 });
      });
      await act(async () => { await vi.advanceTimersByTimeAsync(16); });

      holdNextBounds = true;
      await act(async () => {
        fireEvent.pointerUp(window, { pointerId: 77 });
      });
      await loadPetVideos();

      // 甩出瞬间朝向翻转为朝右（pet-flip），但待机与预加载视频节点均原地复用，不销毁重建解码器
      expect(shownVideo(container).media).toBe(idleVideoBefore);
      expect(shownVideo(container).media.classList.contains("pet-flip")).toBe(true);
      for (const video of preloadedOtherVideos) {
        expect(video.isConnected).toBe(true);
      }
      expect(container.querySelectorAll("video").length).toBe(totalVideosBefore);

      // 飞行推进多帧（期间伴随高频 tauri://move，且异步 setPetBounds 延迟返回），X 坐标单调向右前进绝不回跳
      const trajectoryX: number[] = [];
      for (let step = 0; step < 6; step += 1) {
        await elapse(16);
        await act(async () => { await emit("tauri://move", { x: position.x, y: position.y }); });
        trajectoryX.push(position.x);
        if (step === 3 && resolveDelayedBounds) {
          await act(async () => { resolveDelayedBounds?.(); });
          resolveDelayedBounds = undefined;
        }
      }
      for (let i = 1; i < trajectoryX.length; i += 1) {
        expect(trajectoryX[i]).toBeGreaterThanOrEqual(trajectoryX[i - 1]);
      }
      expect(trajectoryX.at(-1)!).toBeGreaterThan(trajectoryX[0]);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
