import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { InvokeArgs } from "@tauri-apps/api/core";
import type { PlatformCapabilities, Settings, TrashEntry } from "../types";
import { setupTauriMock, type IPCHandler } from "../test/tauri";

vi.mock("../lib/petAutoScale", () => ({ measurePetScale: vi.fn().mockResolvedValue(null) }));
vi.mock("../lib/sound", () => ({
  prepareHintSound: vi.fn(),
  previewHintSound: vi.fn(),
  primeHintSound: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));

/**
 * B2 拆页后的回归网：逐个导航到从 App.tsx 搬出的页面，确认它们在新位置
 * 仍然真的渲染出来（编译通过不等于渲染通过）。找出每个页面独有的文案做断言。
 */

const settings: Settings = {
  baseUrl: "",
  model: "",
  hasApiKey: false,
  templates: [],
  activeTemplateId: "builtin-default",
  selectedAppearanceId: "app-icon",
  petAssets: [],
  petScale: 100,
  shortcuts: [
    { action: "snapshot", accelerator: "Alt+Shift+2" },
    { action: "record", accelerator: null },
  ],
  snapshotFormat: "png",
  saveDir: "",
  recordingDir: "",
  shutterSound: "crisp",
  customSoundPath: null,
  launchOnBoot: false,
  includeCursor: false,
  recordSystemAudio: false,
  recordMicrophone: false,
};

const capabilities: PlatformCapabilities = {
  os: "windows",
  displayServer: "n/a",
  recording: { available: true },
  recordingSystemAudio: { available: true },
  recordingMicrophone: { available: true },
  autostart: { available: true },
  includeCursor: { available: true },
};

function handler(command: string) {
  switch (command) {
    case "load_settings":
      return settings;
    case "platform_capabilities":
      return capabilities;
    case "list_snapshots":
    case "list_trash":
      return [];
    case "list_prompt_history":
      return [];
    case "get_snapshot_dir":
      return "D:\\Snapshots";
    case "get_recording_dir":
      return "D:\\Recordings";
    case "get_recording_status":
      return { phase: "idle", target: null, startedAt: null };
    default:
      return undefined;
  }
}

async function renderApp(handle: IPCHandler = handler) {
  setupTauriMock(handle, { currentWindow: "main", shouldMockEvents: true });
  vi.resetModules();
  const { App } = await import("../App");
  render(<App />);
  // 等设置加载完（加载态消失，出现侧边栏导航）
  await screen.findByRole("button", { name: "历史" });
}

describe("B2 拆页后逐页渲染", () => {
  it.each(["", "D:/Videos"])("从选窗到保存结束只锁定影响录像的目录，独立录像目录为 %s", async (recordingDir) => {
    const { emit } = await import("@tauri-apps/api/event");
    const saved = { ...settings, saveDir: "D:/Images", recordingDir };
    const calls: string[] = [];
    await renderApp((command) => {
      calls.push(command);
      if (command === "load_settings") return saved;
      if (command === "open_recordings_dir") return "D:/Videos";
      return handler(command);
    });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "截图与录制" }));
    const main = within(screen.getByRole("main"));
    const change = await main.findAllByRole("button", { name: "更改" });
    const reset = main.getAllByRole("button", { name: "恢复默认" });
    expect(change).toHaveLength(2);
    expect(reset).toHaveLength(recordingDir ? 2 : 1);
    const check = (locked: boolean) => {
      expect(change[0]).toHaveProperty("disabled", locked && !recordingDir);
      expect(reset[0]).toHaveProperty("disabled", locked && !recordingDir);
      expect(change[1]).toHaveProperty("disabled", locked);
      if (recordingDir) expect(reset[1]).toHaveProperty("disabled", locked);
    };
    check(false);
    const reads = () => calls.filter((command) => command === "get_snapshot_dir" || command === "get_recording_dir").length;
    const initialReads = reads();
    const update = async (phase: "idle" | "starting" | "recording" | "saving") => {
      await act(async () => {
        await emit("recording-changed", { phase, startedAt: phase === "recording" ? 1 : null, target: null });
      });
    };
    await update("starting");
    check(true);
    await update("recording");
    check(true);
    await user.click(main.getByRole("button", { name: /^打开录像文件夹/ }));
    expect(calls).toContain("open_recordings_dir");
    await update("saving");
    check(true);
    await user.click(change[1]);
    expect(calls).not.toContain("save_preferences");
    await update("idle");
    check(false);
    expect(reads()).toBe(initialReads);
  });

  it("取消选窗后立即解锁，读取路径失败仍可打开目录并重试", async () => {
    const { emit } = await import("@tauri-apps/api/event");
    await renderApp((command) => {
      if (command === "get_recording_status") return { phase: "starting", startedAt: null, target: null };
      if (command === "get_recording_dir") return Promise.reject("读取失败");
      if (command === "open_recordings_dir") return "D:/Videos";
      return handler(command);
    });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "截图与录制" }));
    const main = within(screen.getByRole("main"));
    const open = await main.findByRole("button", { name: "打开录像文件夹" });
    const change = main.getAllByRole("button", { name: "更改" })[1];
    expect(change).toHaveProperty("disabled", true);
    await user.click(open);
    expect(open.textContent).toBe("D:/Videos");
    await act(async () => {
      await emit("recording-changed", { phase: "idle", target: null, startedAt: null });
    });
    expect(change).toHaveProperty("disabled", false);
  });

  it("选目录弹窗打开期间恰好开始录制时，迟到的目录选择展示后端占用原因而非环境不支持", async () => {
    let finishDialog!: (selected: string) => void;
    await renderApp((command) => {
      if (command === "save_preferences") {
        return Promise.reject("请等本次录像保存完毕后再更改保存位置");
      }
      return handler(command);
    });
    const { open } = await import("@tauri-apps/plugin-dialog");
    vi.mocked(open).mockImplementationOnce(
      () =>
        new Promise<string>((resolve) => {
          finishDialog = resolve;
        }),
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "截图与录制" }));
    const main = within(screen.getByRole("main"));
    const change = (await main.findAllByRole("button", { name: "更改" }))[1];
    await user.click(change);
    await act(async () => {
      finishDialog("D:/LateVideos");
    });
    expect(await screen.findByText("请等本次录像保存完毕后再更改保存位置")).toBeTruthy();
    expect(screen.queryByText("当前环境不支持选择目录")).toBeNull();
  });

  it.each([false, true])("平台录制 available=%s：仅显示可用选项，并保留其他系统的偏好", async (recording) => {
    const saved = { ...settings, recordMicrophone: true, recordSystemAudio: true, launchOnBoot: true, includeCursor: true };
    const restricted: PlatformCapabilities = {
      ...capabilities,
      recording: { available: recording },
      recordingMicrophone: { available: false },
      autostart: { available: false },
      includeCursor: { available: false },
    };
    const preferences = vi.fn();
    await renderApp((command, payload) => {
      if (command === "load_settings") return saved;
      if (command === "platform_capabilities") return restricted;
      if (command === "save_preferences") preferences(payload);
      return handler(command);
    });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "截图与录制" }));
    expect(screen.queryByRole("switch", { name: "截图带上鼠标指针" })).toBeNull();
    expect(screen.queryByRole("switch", { name: "同时录麦克风" })).toBeNull();
    expect(Boolean(screen.queryByRole("heading", { name: "窗口录屏" }))).toBe(recording);
    expect(Boolean(screen.queryByRole("switch", { name: "同时录系统声音" }))).toBe(recording);
    if (recording) expect(screen.getByRole("switch", { name: "同时录系统声音" })).toHaveProperty("disabled", false);
    expect(screen.queryByRole("switch", { name: "截屏时闪一下" })).toBeNull();
    expect(screen.queryByRole("switch", { name: "开机时静默启动" })).toBeNull();
    expect(screen.queryByRole("radiogroup", { name: "界面语言" })).toBeNull();
    expect(preferences).not.toHaveBeenCalled();
    expect(saved).toMatchObject({ recordMicrophone: true, recordSystemAudio: true, launchOnBoot: true, includeCursor: true });
  });

  it("空状态展示已绑定的截图快捷键，不再放截图或 Prompt 润色按钮", async () => {
    const run = vi.fn((_payload: InvokeArgs | undefined) => Promise.resolve(undefined));
    await renderApp((command, payload) => command === "run_action" ? run(payload) : handler(command));
    const user = userEvent.setup();
    const main = within(screen.getByRole("main"));
    // 默认绑定了截图快捷键：空状态直接显示按键提示，没有截图按钮，也没有设置按钮
    expect(await main.findByText("还没有截图或窗口录屏")).toBeTruthy();
    expect(main.getByText("截图后会自动留在这里")).toBeTruthy();
    expect(main.queryByRole("button", { name: "截图" })).toBeNull();
    expect(main.queryByRole("button", { name: "设置截图快捷键" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Prompt" }));
    expect(await main.findByText("还没有 Prompt 记录")).toBeTruthy();
    expect(main.queryByRole("button", { name: "润色 Prompt" })).toBeNull();
    expect(run).not.toHaveBeenCalled();
  });

  it("空状态未绑定截图快捷键时引导去快捷键设置", async () => {
    const unbound: Settings = {
      ...settings,
      shortcuts: settings.shortcuts.map((shortcut) => shortcut.action === "snapshot" ? { ...shortcut, accelerator: null } : shortcut),
    };
    await renderApp((command) => command === "load_settings" ? unbound : handler(command));
    const main = within(screen.getByRole("main"));
    const user = userEvent.setup();
    await user.click(await main.findByRole("button", { name: "设置截图快捷键" }));
    expect(await screen.findByRole("button", { name: /快捷键：窗口截图/ })).toBeTruthy();
  });

  it("侧栏只有导航，截图录屏走快捷菜单和快捷键；模型和规则只出现在 Prompt 设置", async () => {
    await renderApp();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "截图与录制" }));
    const aside = within(screen.getByRole("complementary"));
    expect(aside.queryByRole("button", { name: "截图" })).toBeNull();
    expect(aside.queryByRole("button", { name: "窗口录屏" })).toBeNull();
    expect(screen.queryByRole("heading", { name: "润色规则" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Prompt" }));
    await user.click(screen.getByRole("button", { name: "设置" }));
    expect(await screen.findByRole("heading", { name: "润色用的模型" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "润色规则" })).toBeTruthy();
  });

  it("默认落在历史页；快捷键行在「设置 · 快捷键」", async () => {
    await renderApp();
    expect(await screen.findByRole("heading", { name: "历史" })).toBeTruthy();
    expect(await screen.findByText("还没有截图或窗口录屏")).toBeTruthy();
    await userEvent.setup().click(screen.getByRole("button", { name: /^快捷键/ }));
    expect(
      await screen.findByRole("button", { name: "快捷键：窗口截图，当前按键：Alt+Shift+2" }),
    ).toBeTruthy();
    expect(screen.queryByRole("heading", { name: /^Prompt$/ })).toBeNull();
    expect(screen.queryByText("应用数据目录（默认）")).toBeNull();
    expect(screen.queryByText("系统「下载」目录")).toBeNull();
  });

  it("保存路径显示为可点击的虚线按钮，不再提供单独的打开按钮", async () => {
    const calls: string[] = [];
    await renderApp((command) => {
      if (command === "open_snapshots_dir" || command === "open_recordings_dir") {
        calls.push(command);
        return command === "open_snapshots_dir" ? "D:\\Snapshots" : "D:\\Recordings";
      }
      return handler(command);
    });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: /^截图与录制/ }));

    expect(await screen.findByText("保存快照到")).toBeTruthy();
    expect(screen.getByText("保存录像到")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "打开" })).toBeNull();
    const snapshot = await screen.findByRole("button", { name: /^打开快照文件夹：D:\\Snapshots$/ });
    const recording = screen.getByRole("button", { name: /^打开录像文件夹：D:\\Recordings$/ });
    expect(snapshot.classList.contains("storage-path")).toBe(true);
    expect(recording.classList.contains("storage-path")).toBe(true);
    await user.click(snapshot);
    await user.click(recording);
    await waitFor(() => expect(calls).toEqual(["open_snapshots_dir", "open_recordings_dir"]));
  });

  it.each([
    [/^历史/, "还没有截图或窗口录屏"],
    [/^回收站$/, "回收站为空"],
    [/^Prompt$/, "还没有 Prompt 记录"],
    [/^应用图标/, "自由走动"],
    [/^截图与录制/, "截图时"],
    [/^快捷键/, "窗口截图"],
  ])("导航到「%s」能渲染出该页独有内容", async (navLabel, marker) => {
    await renderApp();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: navLabel }));
    // 换页不等旧页淡出，新页内容应当马上出现
    expect(await screen.findAllByText(marker, { exact: false })).not.toHaveLength(0);
  });

  it("回收站只在图片缩略图上预览归档原图，滚动和键盘操作可收起", async () => {
    const entries: TrashEntry[] = [
      { id: "101-1-0", trashedAt: 100, kind: "snapshot", record: {
        id: "source", fileName: "original.webp", appName: "Codex", width: 800, height: 600, createdAt: 1, sizeBytes: 1000,
      } },
      { id: "101-1-1", trashedAt: 101, kind: "recording", record: {
        id: "video", fileName: "video.mp4", appName: "Terminal", createdAt: 2, sizeBytes: 2400,
      } },
    ];
    const user = userEvent.setup();
    await renderApp((command) => command === "list_trash" ? structuredClone(entries) : handler(command));
    await user.click(screen.getByRole("button", { name: "回收站" }));
    const thumb = await screen.findByRole("img", { name: "放大查看：Codex" });
    expect(thumb.querySelector("img")?.getAttribute("loading")).toBe("eager");
    const list = screen.getByRole("region", { name: "回收站内容" });
    fireEvent.pointerEnter(screen.getByText("Codex"));
    fireEvent.pointerEnter(list.querySelectorAll(".trash-thumb")[1]);
    expect(screen.queryByRole("tooltip")).toBeNull();
    expect(document.querySelector(".hover-preview-full")).toBeNull();

    fireEvent.pointerEnter(thumb, { clientX: 220 });
    const tip = screen.getByRole("tooltip");
    expect(tip.textContent).toBe("");
    expect(tip.querySelector(".hover-preview-foot, time")).toBeNull();
    const original = tip.querySelector<HTMLImageElement>(".hover-preview-full")!;
    expect(decodeURIComponent(original.src)).toContain("trash-image/101-1-0");
    expect(decodeURIComponent(tip.querySelector<HTMLImageElement>(".hover-preview-thumb")!.src)).toContain("trash-thumb/101-1-0");
    fireEvent.error(original);
    expect(original.classList.contains("is-loaded")).toBe(false);
    fireEvent.pointerLeave(thumb);
    expect(screen.queryByRole("tooltip")).toBeNull();

    fireEvent.pointerEnter(thumb, { clientX: 220 });
    fireEvent.scroll(list);
    fireEvent.pointerEnter(thumb, { clientX: 220 });
    expect(screen.queryByRole("tooltip")).toBeNull();
    const row = thumb.closest("li")!;
    expect(within(row).queryByRole("button", { name: "恢复 original.webp" })).toBeNull();
    act(() => row.focus());
    await user.tab();
    expect(document.activeElement).toBe(thumb);
    expect(screen.getByRole("tooltip")).toBeTruthy();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("tooltip")).toBeNull();
    await user.keyboard("{ArrowLeft}");
    expect(document.activeElement).toBe(row);
    const restore = within(row).getByRole("button", { name: "恢复 original.webp" });
    await user.tab();
    expect(document.activeElement).toBe(restore);
    await user.keyboard("{ArrowRight}");
    expect(within(row).queryByRole("button")).toBeNull();
    expect(document.activeElement).toBe(row);
    await user.keyboard("{ArrowLeft}");
    await user.keyboard("{Escape}");
    expect(within(row).queryByRole("button", { name: "恢复 original.webp" })).toBeNull();
    expect(document.activeElement).toBe(row);
  });

  it("大回收站只渲染视口附近的行，滚到底和清空仍能访问完整列表", async () => {
    let entries = Array.from({ length: 1000 }, (_, index) => ({
      id: `trash-${index}`, trashedAt: 1000 - index, kind: "snapshot",
      record: { id: `snapshot-${index}`, fileName: `${index}.png`, appName: `App ${index}`, width: 800, height: 400, createdAt: 1, sizeBytes: 2000 },
    }));
    const purged = vi.fn();
    await renderApp((command, args) => {
      if (command === "list_trash") return entries;
      if (command === "purge_trash") {
        purged((args as { ids: string[] }).ids);
        entries = [];
      }
      return handler(command);
    });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "回收站" }));
    const region = screen.getByRole("region", { name: "回收站内容" });
    const first = (await screen.findByText("App 0")).closest("li")!;
    expect(first.getAttribute("aria-setsize")).toBe("1000");
    expect(region.querySelectorAll("li").length).toBeLessThan(60);
    expect(region.querySelector('img[loading="lazy"]')).toBeTruthy();
    const height = parseFloat(first.style.height);
    fireEvent.scroll(region, { target: { scrollTop: 990 * height } });
    const last = (await screen.findByText("App 999")).closest("li")!;
    expect(last.getAttribute("aria-posinset")).toBe("1000");
    expect(screen.queryByText("App 0")).toBeNull();
    expect(within(document.querySelector(".trash-page .mw-toolbar")!).queryByRole("button", { name: "清空回收站" })).toBeNull();
    const ids = entries.map((entry) => entry.id);
    fireEvent.contextMenu(screen.getByRole("button", { name: "回收站" }));
    await user.click(screen.getByRole("menuitem", { name: "清空回收站" }));
    await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "清空回收站" }));
    expect(await screen.findByRole("heading", { name: "回收站为空" })).toBeTruthy();
    expect(purged).toHaveBeenCalledWith(ids);
  });

  it("资料库回收站可恢复原图，永久删除前会确认", async () => {
    const original = {
      id: "original", fileName: "original.png", appName: "Codex",
      width: 200, height: 100, createdAt: 1, sizeBytes: 1200,
    };
    const recording = {
      id: "recording", fileName: "Snapshot-recording.mp4", appName: "Terminal",
      createdAt: 2, sizeBytes: 2400,
    };
    let entries: TrashEntry[] = [
      { id: "trash-original", trashedAt: 4, kind: "snapshot", record: original },
      { id: "trash-recording", trashedAt: 3, kind: "recording", record: recording },
    ];
    let restored = false;
    const purged = vi.fn();
    await renderApp((command, args) => {
      if (command === "list_trash") return structuredClone(entries);
      if (command === "list_snapshots") return restored ? [original] : [];
      if (command === "restore_trash") {
        expect((args as { id: string }).id).toBe("trash-original");
        entries = entries.filter((entry) => entry.id !== "trash-original");
        restored = true;
      }
      if (command === "purge_trash") {
        const { ids } = args as { ids: string[] };
        purged(ids);
        entries = entries.filter((entry) => !ids.includes(entry.id));
      }
      return handler(command);
    });
    const user = userEvent.setup();
    const library = screen.getByRole("heading", { name: "资料库" }).parentElement!;
    await user.click(within(library).getByRole("button", { name: "回收站" }));
    const thumb = await screen.findByRole("img", { name: "放大查看：Codex" });
    fireEvent.pointerEnter(thumb);
    expect(screen.getByRole("tooltip")).toBeTruthy();
    const row = thumb.closest("li")!;
    const otherRow = screen.getByText("Terminal").closest("li")!;
    expect(within(row).queryByRole("button", { name: "永久删除 original.png" })).toBeNull();
    const at = (x: number, y: number) => ({ pointerId: 1, isPrimary: true, pointerType: "touch", button: 0, clientX: x, clientY: y });
    function swipeBy(dx: number) {
      const start = screen.getByText("Codex");
      const firstMove = at(120 + Math.sign(dx) * 15, 110);
      fireEvent.pointerDown(start, at(120, 110));
      fireEvent.pointerMove(start, firstMove);
      // 触屏会先隐式捕获按下的元素，整行接管后原元素才失去捕获。
      fireEvent.lostPointerCapture(start, firstMove);
      fireEvent.pointerMove(row, at(120 + dx, 113));
      fireEvent.pointerUp(row, at(120 + dx, 113));
    }
    swipeBy(67);
    expect(within(row).queryByRole("button")).toBeNull();
    fireEvent.pointerDown(row, at(120, 110));
    fireEvent.pointerMove(row, at(126, 170));
    fireEvent.pointerUp(row, at(126, 170));
    expect(within(row).queryByRole("button", { name: "永久删除 original.png" })).toBeNull();
    fireEvent.pointerDown(row, at(120, 110));
    fireEvent.pointerMove(row, at(53, 113));
    fireEvent.pointerCancel(row, at(53, 113));
    expect(within(row).queryByRole("button", { name: "永久删除 original.png" })).toBeNull();
    fireEvent.pointerDown(row, at(120, 110));
    fireEvent.pointerMove(row, at(90, 110));
    fireEvent.lostPointerCapture(row, at(90, 110));
    fireEvent.pointerUp(row, at(53, 113));
    expect(within(row).queryByRole("button")).toBeNull();
    swipeBy(-67);
    expect(within(row).getByRole("button", { name: "恢复 original.png" })).toBeTruthy();
    expect(within(row).getByRole("button", { name: "永久删除 original.png" })).toBeTruthy();
    expect(within(otherRow).queryByRole("button", { name: "永久删除 Snapshot-recording.mp4" })).toBeNull();
    swipeBy(67);
    expect(within(row).queryByRole("button")).toBeNull();
    swipeBy(-67);
    fireEvent.wheel(otherRow, { deltaX: 25 });
    fireEvent.wheel(otherRow, { deltaX: 25 });
    expect(within(otherRow).getByRole("button", { name: "永久删除 Snapshot-recording.mp4" })).toBeTruthy();
    expect(within(row).queryByRole("button", { name: "恢复 original.png" })).toBeNull();
    fireEvent.wheel(otherRow, { deltaX: -52 });
    expect(within(otherRow).queryByRole("button", { name: "永久删除 Snapshot-recording.mp4" })).toBeNull();
    fireEvent.keyDown(row, { key: "ArrowLeft" });
    fireEvent.click(screen.getByRole("button", { name: "永久删除 original.png" }));
    expect(screen.queryByRole("tooltip")).toBeNull();
    await user.keyboard("{Escape}");
    expect(purged).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "永久删除 original.png" })).toBe(document.activeElement);
    fireEvent.click(screen.getByRole("button", { name: "恢复 original.png" }));
    expect(screen.queryByRole("tooltip")).toBeNull();
    await waitFor(() => expect(screen.queryByText("Codex")).toBeNull());
    const trashNav = within(library).getByRole("button", { name: "回收站" });
    fireEvent.contextMenu(trashNav);
    await user.click(screen.getByRole("menuitem", { name: "清空回收站" }));
    await user.keyboard("{Escape}");
    expect(purged).not.toHaveBeenCalled();
    fireEvent.contextMenu(trashNav);
    await user.click(screen.getByRole("menuitem", { name: "清空回收站" }));
    await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "清空回收站" }));
    expect(await screen.findByRole("heading", { name: "回收站为空" })).toBeTruthy();
    expect(purged).toHaveBeenCalledWith(["trash-recording"]);
    await user.click(within(library).getByRole("button", { name: "历史" }));
    expect(await screen.findByRole("button", { name: "标注：Codex" })).toBeTruthy();
  });

  it("截图和 Prompt 分在资料库的两页，Prompt 可展开原文与润色文", async () => {
    const createdAt = new Date(2026, 9, 24, 9, 5).getTime();
    await renderApp((command) => {
      if (command === "list_snapshots") {
        return [{
          id: "snap-1",
          fileName: "snap-1.png",
          appName: "Codex",
          width: 800,
          height: 600,
          sizeBytes: 1200,
          createdAt: createdAt + 60_000,
        }];
      }
      if (command === "list_prompt_history") {
        return [{
          id: "prompt-1",
          createdAt,
          template: "清晰、可执行",
          original: "帮我把按钮改得更容易找到",
          polished: "请提高主操作按钮的视觉层级，并明确其交互状态。",
        }];
      }
      return handler(command);
    });
    const user = userEvent.setup();

    // 截图页只放截图
    expect(await screen.findByRole("button", { name: "标注：Codex" })).toBeTruthy();
    // Prompt 页为保草稿常驻挂载但隐藏，可见内容以当前页为准
    const visiblePage = () => within(document.querySelector<HTMLElement>(".page-view:not([hidden])")!);
    expect(visiblePage().queryByText("帮我把按钮改得更容易找到")).toBeNull();
    expect(screen.queryByRole("tablist", { name: "历史类型" })).toBeNull();

    await user.click(screen.getByRole("button", { name: /^Prompt$/ }));
    expect(await screen.findByText("09:05")).toBeTruthy();
    expect(visiblePage().queryByRole("button", { name: "标注：Codex" })).toBeNull();
    const summary = visiblePage().getAllByText("帮我把按钮改得更容易找到")[0].closest("summary");
    expect(summary).toBeTruthy();
    await user.click(summary!);
    expect(visiblePage().getAllByText("帮我把按钮改得更容易找到")).toHaveLength(2);
    expect(visiblePage().getAllByText("请提高主操作按钮的视觉层级，并明确其交互状态。")).toHaveLength(2);
  });

  it("桌面伴侣页里拖桌宠大小：存下百分比，旁边跟着显示", async () => {
    const calls: Array<{ command: string; payload?: InvokeArgs }> = [];
    await renderApp((command, payload) => {
      calls.push({ command, payload });
      if (command === "save_preferences") return { ...settings, ...(payload as { prefs: Partial<Settings> }).prefs };
      return handler(command);
    });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: /^应用图标/ }));
    const slider = await screen.findByRole("slider", { name: "大小" });
    fireEvent.change(slider, { target: { value: "150" } });
    expect(await screen.findByText("150%")).toBeTruthy();
    await waitFor(() =>
      expect(calls.find((call) => call.command === "save_preferences")?.payload).toEqual({ prefs: { petScale: 150 } }),
    );
    await user.click(screen.getByRole("button", { name: "恢复默认" }));
    expect(await screen.findByText("100%")).toBeTruthy();
    await waitFor(() =>
      expect(calls.filter((call) => call.command === "save_preferences").at(-1)?.payload).toEqual({ prefs: { petScale: 100 } }),
    );
  });

  it("形象基准按 id 单独保存，换同名形象和保存失败都不会改变全局大小", async () => {
    let saved: Settings = {
      ...settings,
      selectedAppearanceId: "whale",
      petAssets: [
        { id: "makima", name: "同名", path: "m.gif", entry: "idle.gif", animations: ["idle.gif"] },
        { id: "whale", name: "同名", path: "w.webm", entry: "idle.webm", animations: ["idle.webm"] },
      ],
    };
    localStorage.setItem("snapshot-pet-base-scales", JSON.stringify({ whale: 200 }));
    const preferences = vi.fn();
    await renderApp((command, payload) => {
      if (command === "load_settings") return saved;
      if (command === "save_preferences") preferences(payload);
      return handler(command);
    });
    // 侧栏里两只同名；点名字打开桌面上那只（whale）的详情
    await userEvent.setup().click(document.querySelector<HTMLElement>('[data-pet-id="whale"] .nav-pet-main')!);
    const baseline = await screen.findByRole("slider", { name: "100% 基准大小" });
    expect(baseline).toHaveProperty("value", "200");
    fireEvent.change(baseline, { target: { value: "160" } });
    await waitFor(() => expect(baseline).toHaveProperty("value", "160"));
    expect(JSON.parse(localStorage.getItem("snapshot-pet-base-scales")!)).toEqual({ whale: 160 });
    expect(preferences).not.toHaveBeenCalled();
    expect(saved.petScale).toBe(100);

    await userEvent.setup().click(screen.getByRole("button", { name: "自动适配" }));
    expect(baseline).toHaveProperty("value", "100");
    expect(JSON.parse(localStorage.getItem("snapshot-pet-base-scales")!)).toEqual({});
    fireEvent.change(baseline, { target: { value: "160" } });

    saved = { ...saved, selectedAppearanceId: "makima" };
    const { emit } = await import("@tauri-apps/api/event");
    await act(async () => { await emit("settings-changed", saved); });
    // 桌面伴侣页按侧栏里点的那只调基准；换到 makima 再看
    await userEvent.setup().click(document.querySelector<HTMLElement>('[data-pet-id="makima"] .nav-pet-main')!);
    expect(baseline).toHaveProperty("value", "100");
    expect(screen.getByRole("slider", { name: "大小" })).toHaveProperty("value", "100");
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("保存基准失败"); });
    fireEvent.change(baseline, { target: { value: "150" } });
    expect(await screen.findByRole("alert")).toHaveProperty("textContent", expect.stringContaining("保存基准失败"));
    expect(baseline).toHaveProperty("value", "100");
    expect(JSON.parse(localStorage.getItem("snapshot-pet-base-scales")!)).toEqual({ whale: 160 });
    expect(saved.petScale).toBe(100);
  });

  it("桌面伴侣页的自由走动、随机动作和重力分别保存", async () => {
    const calls: Array<{ command: string; payload?: InvokeArgs }> = [];
    await renderApp((command, payload) => {
      calls.push({ command, payload });
      if (command === "save_preferences") return { ...settings, ...(payload as { prefs: Partial<Settings> }).prefs };
      return handler(command);
    });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: /^应用图标/ }));

    const wander = await screen.findByRole("switch", { name: "自由走动" });
    const random = screen.getByRole("switch", { name: "随机动作" });
    const gravity = screen.getByRole("switch", { name: "重力" });
    expect(wander.getAttribute("aria-checked")).toBe("false");
    expect(random.getAttribute("aria-checked")).toBe("false");
    expect(gravity.getAttribute("aria-checked")).toBe("true");

    await user.click(wander);
    await waitFor(() =>
      expect(calls.some((call) => call.command === "save_preferences" && JSON.stringify(call.payload) === JSON.stringify({ prefs: { petWander: true } }))).toBe(true),
    );
    await user.click(random);
    await waitFor(() =>
      expect(calls.some((call) => call.command === "save_preferences" && JSON.stringify(call.payload) === JSON.stringify({ prefs: { petRandomActions: true } }))).toBe(true),
    );
    await user.click(gravity);
    await waitFor(() =>
      expect(calls.some((call) => call.command === "save_preferences" && JSON.stringify(call.payload) === JSON.stringify({ prefs: { petGravity: false } }))).toBe(true),
    );
  });

  it("快门声没有单独试听按钮，点类型即切换并播放，重复点当前类型也播放", async () => {
    const saves: Array<Record<string, unknown>> = [];
    await renderApp((command, payload) => {
      if (command === "save_preferences") {
        const prefs = (payload as { prefs: Record<string, unknown> }).prefs;
        saves.push(prefs);
        return { ...settings, ...prefs };
      }
      return handler(command);
    });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: /^截图与录制/ }));

    const shutter = await screen.findByRole("radiogroup", { name: "快门声" });
    expect(within(shutter).getAllByRole("radio").map((button) => button.textContent)).toEqual([
      "清脆",
      "轻柔",
      "静音",
      "自定义",
    ]);
    expect(screen.queryByRole("button", { name: "试听" })).toBeNull();

    const { previewHintSound } = await import("../lib/sound");
    const preview = vi.mocked(previewHintSound);
    preview.mockClear();

    await user.click(within(shutter).getByRole("radio", { name: "轻柔" }));
    expect(preview).toHaveBeenLastCalledWith("soft", null, 80);
    await waitFor(() => expect(within(shutter).getByRole("radio", { name: "轻柔" }).getAttribute("aria-checked")).toBe("true"));
    expect(saves).toContainEqual({ shutterSound: "soft" });

    preview.mockClear();
    saves.length = 0;
    await user.click(within(shutter).getByRole("radio", { name: "轻柔" }));
    expect(preview).toHaveBeenCalledTimes(1);
    expect(preview).toHaveBeenLastCalledWith("soft", null, 80);
    expect(saves).toHaveLength(0);

    preview.mockClear();
    await user.click(within(shutter).getByRole("radio", { name: "静音" }));
    expect(preview).not.toHaveBeenCalled();
    await waitFor(() => expect(within(shutter).getByRole("radio", { name: "静音" }).getAttribute("aria-checked")).toBe("true"));

    preview.mockClear();
    await user.click(within(shutter).getByRole("radio", { name: "清脆" }));
    expect(preview).toHaveBeenLastCalledWith("crisp", null, 80);
    await waitFor(() => expect(within(shutter).getByRole("radio", { name: "清脆" }).getAttribute("aria-checked")).toBe("true"));
  });

  it("自定义快门声导入成功后立即播放导入的那份", async () => {
    const dialog = await import("@tauri-apps/plugin-dialog");
    vi.mocked(dialog.open).mockResolvedValue("/sounds/ding.wav");
    const saved = { ...settings, shutterSound: "custom" as const, customSoundPath: "/data/sounds/ding.wav" };
    await renderApp((command) => {
      if (command === "import_custom_sound") return saved;
      return handler(command);
    });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: /^截图与录制/ }));
    const shutter = await screen.findByRole("radiogroup", { name: "快门声" });

    const { previewHintSound } = await import("../lib/sound");
    const preview = vi.mocked(previewHintSound);
    preview.mockClear();

    await user.click(within(shutter).getByRole("radio", { name: "自定义" }));
    await waitFor(() => expect(preview).toHaveBeenLastCalledWith("crisp", "/data/sounds/ding.wav", 80));
    await waitFor(() => expect(within(shutter).getByRole("radio", { name: "自定义" }).getAttribute("aria-checked")).toBe("true"));
  });

  it("截图固定复制并存历史，不再提供截完之后选项", async () => {
    await renderApp();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: /^截图与录制/ }));

    expect(await screen.findByRole("heading", { name: "截图" })).toBeTruthy();
    expect(screen.queryByRole("radiogroup", { name: "截完之后" })).toBeNull();
    expect(screen.queryByRole("radio", { name: "仅保存" })).toBeNull();
    expect(screen.queryByRole("radio", { name: "打开标注" })).toBeNull();
    expect(screen.queryByRole("radio", { name: /另存为/ })).toBeNull();
  });

  it("主导航固定为简洁侧栏，不再显示独立主题与外观选项", async () => {
    await renderApp();
    const nav = screen.getByRole("navigation", { name: "主导航" });
    // 导入按钮与伴侣名称各是一个按钮，不再显示独立选择圆圈。
    expect(within(nav).getAllByRole("button").map((button) => button.textContent)).toEqual([
      "历史", "Prompt", "回收站", "截图与录制", "快捷键", "", "应用图标",
    ]);
    expect(within(nav).getByRole("button", { name: "导入伴侣素材…" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^主题库/ })).toBeNull();
    expect(document.querySelector(".companion")).toBeNull();

    const user = userEvent.setup();
    await user.click(within(nav).getByRole("button", { name: /^应用图标/ }));
    expect(await screen.findByRole("slider", { name: "大小" })).toBeTruthy();
    expect(screen.queryByRole("radiogroup", { name: "布局主题" })).toBeNull();
    expect(screen.queryByRole("radiogroup", { name: "颜色" })).toBeNull();
    expect(screen.queryByRole("radiogroup", { name: "动效" })).toBeNull();
  });
});
// jsdom 未实现 Element.prototype.scrollTo；App 换页后会调用它回到顶部。
if (!Element.prototype.scrollTo) {
  Element.prototype.scrollTo = () => {};
}
