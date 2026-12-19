import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { emit } from "@tauri-apps/api/event";
import type { InvokeArgs } from "@tauri-apps/api/core";
import type { PlatformCapabilities, Settings } from "./types";
import { invokeArgs, setupTauriMock } from "./test/tauri";
import { App } from "./App";
import * as edition from "./lib/edition";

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

function renderApp(handle: (command: string, payload?: InvokeArgs) => unknown) {
  setupTauriMock((command, payload) => {
    const result = handle(command, payload);
    return result === undefined && command === "list_trash" ? [] : result;
  }, { currentWindow: "main", shouldMockEvents: true });
  render(<App />);
}

describe("Snapshot Lite", () => {
  it("只加载核心页面，快速操作和停止录制均可直达", async () => {
    vi.spyOn(edition, "LITE", "get").mockReturnValue(true);
    const calls: Array<[string, InvokeArgs | undefined]> = [];
    renderApp((command, payload) => {
      calls.push([command, payload]);
      if (command === "load_settings") return { ...settings, petAssets: undefined, templates: undefined };
      if (command === "platform_capabilities") return { ...capabilities, clipboardHistory: { available: true } };
      if (command === "stop_recording") return { phase: "idle", message: "两段均已保存到历史" };
      if (command === "list_snapshots" || command === "list_recordings" || command === "list_trash") return [];
    });
    const nav = within(await screen.findByRole("navigation", { name: "主导航" }));
    const user = userEvent.setup();
    expect(nav.getAllByRole("button").map((item) => item.textContent)).toEqual([
      "快速操作", "历史", "回收站", "截图和录屏", "快捷键",
    ]);
    await user.click(nav.getByRole("button", { name: "快速操作" }));
    expect(calls).toContainEqual(["run_action", { action: "palette", targetId: null }]);
    await act(async () => {
      await emit("recording-changed", { phase: "recording", target: "Notes", startedAt: 123 });
    });
    await user.click(nav.getByRole("button", { name: "停止录制 · Notes" }));
    expect(calls).toContainEqual(["stop_recording", { startedAt: 123 }]);
    expect(await screen.findByText("两段均已保存到历史")).toBeTruthy();
    expect(calls.map(([name]) => name)).not.toContain("list_trash");
    await user.click(nav.getByRole("button", { name: "回收站" }));
    expect(calls.map(([name]) => name)).toContain("list_trash");
    expect(calls.filter(([name]) => /clipboard_history|prompts|prompt_history|pet_catalog|search_image_text/.test(name))).toEqual([]);
  });
});

describe("主窗口后台预读", () => {
  it("只预读数据，切页复用结果，连续复制和收藏不重读整份列表", async () => {
    const clip = (id: string, createdAt: number) => ({
      id, createdAt, kind: "text", text: id, width: 0, height: 0, hash: id,
    });
    const clipboard = vi.fn(() => [clip("old", 2), clip("expired", 1)]);
    const trash = vi.fn(() => [{
      id: "trash-1", trashedAt: 5, kind: "recording",
      record: { id: "video", fileName: "test.mp4", appName: "Terminal", createdAt: 4, sizeBytes: 2000 },
    }]);
    renderApp((command) => {
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return { ...capabilities, clipboardHistory: { available: true } };
      if (command === "list_snapshots" || command === "list_recordings") return [];
      if (command === "list_clipboard_history") return clipboard();
      if (command === "list_trash") return trash();
    });
    const user = userEvent.setup();
    const nav = (name: string) => screen.getByRole("button", { name });
    await waitFor(() => expect(clipboard).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(trash).toHaveBeenCalledTimes(1));
    expect(document.querySelector(".clip-entry, .trash-row")).toBeNull();
    await act(async () => {
      await emit("snapshots-changed");
      await emit("recordings-changed");
      const change = { entry: clip("latest", 3), limit: 2 };
      await emit("clipboard-history-changed", change);
      await emit("clipboard-history-changed", change);
    });
    await user.click(nav("剪贴板"));
    expect(screen.getAllByText("latest")).toHaveLength(1);
    expect(screen.getByText("old")).toBeTruthy();
    expect(screen.queryByText("expired")).toBeNull();
    await act(async () => { await emit("clipboard-history-changed", { entry: clip("live", 4), limit: 2 }); });
    expect(screen.getByText("live")).toBeTruthy();
    expect(screen.queryByText("old")).toBeNull();
    await user.click(nav("回收站"));
    expect(screen.getByText("Terminal")).toBeTruthy();
    expect(trash).toHaveBeenCalledTimes(1);
    await user.click(nav("历史"));
    await act(async () => { await emit("trash-added"); });
    await waitFor(() => expect(trash).toHaveBeenCalledTimes(2));
    await user.click(nav("剪贴板"));
    expect(screen.getByText("live")).toBeTruthy();
    expect(clipboard).toHaveBeenCalledTimes(1);
  });
});

describe("主窗口 Prompt 页的内嵌 Prompt 库", () => {
  it("只提供一个新建入口，换页和快捷入口保留草稿，隐藏时不接管快捷键", async () => {
    const calls: string[] = [];
    renderApp((command) => {
      calls.push(command);
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return capabilities;
      if (command === "list_saved_prompts" || command === "list_snapshots") return [];
      return undefined;
    });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Prompt" }));
    await user.click(screen.getByRole("button", { name: "Prompt 库" }));
    const main = within(screen.getByRole("main"));
    await main.findByText("这里还空着");
    expect(main.getAllByRole("button", { name: "新建" })).toHaveLength(1);
    await user.keyboard("{Meta>}n{/Meta}");
    expect(main.queryByRole("textbox", { name: "正文" })).toBeNull();
    await user.click(main.getByRole("button", { name: "新建" }));
    expect(main.queryByRole("button", { name: "返回" })).toBeNull();
    expect(main.getByRole("button", { name: "取消" })).toBeTruthy();
    await user.type(main.getByRole("textbox", { name: "正文" }), "暂未保存的 Prompt 草稿");
    await user.click(screen.getByRole("button", { name: "历史" }));
    await main.findByRole("heading", { name: "历史" });
    await user.keyboard("{Meta>}s{/Meta}");
    expect(calls).not.toContain("save_saved_prompt");
    await user.keyboard("{Meta>}f{/Meta}");
    expect(document.activeElement).toBe(main.getByRole("textbox", { name: "搜索截图" }));
    await act(async () => { await emit("prompt-library-opened"); });
    expect(await main.findByRole("textbox", { name: "正文" })).toHaveProperty("value", "暂未保存的 Prompt 草稿");
    await user.keyboard("{Escape}");
    await main.findByText("这里还空着");
    expect(document.activeElement).not.toBe(main.getByRole("textbox", { name: "搜索" }));
    await user.keyboard("{Escape}");
    expect(main.getByRole("heading", { name: "Prompt" })).toBeTruthy();
    expect(calls).not.toContain("show_prompt_library");
  });

  it("工具栏在历史、库、设置三个区块间切换，草稿跨区块保留", async () => {
    renderApp((command) => {
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return capabilities;
      if (command === "list_saved_prompts" || command === "list_snapshots" || command === "list_prompt_history") return [];
      return undefined;
    });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Prompt" }));
    const main = within(screen.getByRole("main"));
    await main.findByText("还没有 Prompt 记录");

    await user.click(main.getByRole("button", { name: "Prompt 库" }));
    await main.findByText("这里还空着");
    // 点击库按钮只切区块，不把焦点送进搜索框（搜索框聚焦时会展开）
    const librarySearch = main.getByRole("textbox", { name: "搜索" });
    expect(document.activeElement).not.toBe(librarySearch);
    // 全局入口（快捷键、快捷菜单）打开库时才聚焦搜索
    await act(async () => { await emit("prompt-library-opened"); });
    await waitFor(() => expect(document.activeElement).toBe(librarySearch));

    await user.click(main.getByRole("button", { name: "新建" }));
    await user.type(main.getByRole("textbox", { name: "正文" }), "跨区块草稿");

    // 切去设置再回来：编辑器草稿还在，工具栏始终只有一个
    await user.click(main.getByRole("button", { name: "设置" }));
    await main.findByRole("heading", { name: "润色用的模型" });
    expect(main.queryByRole("textbox", { name: "正文" })).toBeNull();
    await user.click(main.getByRole("button", { name: "Prompt 库" }));
    expect(await main.findByRole("textbox", { name: "正文" })).toHaveProperty("value", "跨区块草稿");
    expect(main.getAllByRole("banner")).toHaveLength(1);

    // 再点一次库按钮回到历史
    await user.click(main.getByRole("button", { name: "Prompt 库" }));
    await main.findByText("还没有 Prompt 记录");
  });

  it("读取失败可以重试；保存失败仍保留正文和可操作的编辑器", async () => {
    let attempts = 0;
    renderApp((command) => {
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return capabilities;
      if (command === "list_saved_prompts") return ++attempts === 1 ? Promise.reject("无法读取文件") : [];
      if (command === "save_saved_prompt") return Promise.reject("磁盘不可写");
      return undefined;
    });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Prompt" }));
    await user.click(screen.getByRole("button", { name: "Prompt 库" }));
    const main = within(screen.getByRole("main"));
    expect(await main.findByRole("alert")).toHaveProperty("textContent", expect.stringContaining("无法读取文件"));
    await user.click(main.getByRole("button", { name: "重试" }));
    await user.click(await main.findByRole("button", { name: "新建" }));
    await user.type(main.getByRole("textbox", { name: "正文" }), "保存失败也不能丢失");
    await user.click(main.getByRole("button", { name: "保存" }));
    await waitFor(() => expect(main.getByRole("alert").textContent).toContain("磁盘不可写"));
    expect(main.getByRole("textbox", { name: "正文" })).toHaveProperty("value", "保存失败也不能丢失");
    expect(main.getByRole("button", { name: "保存" })).toHaveProperty("disabled", false);
    await user.click(main.getByRole("button", { name: "取消" }));
    await main.findByText("这里还空着");
    expect(document.activeElement).not.toBe(main.getByRole("textbox", { name: "搜索" }));
  });

  it("新建、编辑取消或保存回到列表时不自动展开顶栏搜索框，且编辑态不展示重复返回按钮", async () => {
    let saved: Array<{ id: string; title: string; content: string; updatedAt: number }> = [];
    renderApp((command, payload) => {
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return capabilities;
      if (command === "list_saved_prompts") return saved;
      if (command === "list_snapshots" || command === "list_prompt_history") return [];
      if (command === "save_saved_prompt") {
        const draft = invokeArgs(payload).input as { title?: string; content?: string };
        saved = [{ id: "p-1", title: String(draft.title || ""), content: String(draft.content || ""), updatedAt: 1 }];
        return saved;
      }
      return undefined;
    });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Prompt" }));
    const main = within(screen.getByRole("main"));
    await user.click(main.getByRole("button", { name: "Prompt 库" }));
    await main.findByText("这里还空着");

    // 空态点击新建 -> 取消回到列表：搜索框不获焦展开
    await user.click(main.getByRole("button", { name: "新建" }));
    expect(main.queryByRole("button", { name: "返回" })).toBeNull();
    await user.click(main.getByRole("button", { name: "取消" }));
    await main.findByText("这里还空着");
    expect(document.activeElement).not.toBe(main.getByRole("textbox", { name: "搜索" }));

    // 新建并保存回到列表：搜索框同样保持收起；进入编辑也不显示「返回」，点取消后搜索框仍不展开
    await user.click(main.getByRole("button", { name: "新建" }));
    await user.type(main.getByRole("textbox", { name: "名称" }), "审查模板");
    await user.type(main.getByRole("textbox", { name: "正文" }), "重点检查并发与回滚");
    await user.click(main.getByRole("button", { name: "保存" }));
    await main.findByText("审查模板");
    expect(document.activeElement).not.toBe(main.getByRole("textbox", { name: "搜索" }));

    await user.click(main.getByRole("button", { name: "编辑" }));
    expect(main.queryByRole("button", { name: "返回" })).toBeNull();
    await user.click(main.getByRole("button", { name: "取消" }));
    await main.findByText("审查模板");
    expect(document.activeElement).not.toBe(main.getByRole("textbox", { name: "搜索" }));
  });
});

describe("global shortcuts", () => {
  it("hands an edited binding to the backend immediately and shows its verdict", async () => {
    const calls: Array<{ command: string; payload?: InvokeArgs }> = [];
    renderApp((command, payload) => {
      calls.push({ command, payload });
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return capabilities;
      if (command === "get_shortcut_conflicts") return [];
      // 其他程序占用的键仍由系统注册结果决定。
      if (command === "save_shortcuts") return Promise.reject("快捷键已被其他程序占用");
      return undefined;
    });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: /^快捷键/ }));

    const recordRow = await screen.findByRole("button", { name: "快捷键：窗口录屏，当前按键：未设置" });
    await user.click(recordRow);
    recordRow.focus();
    await user.keyboard("{Alt>}{Shift>}3{/Shift}{/Alt}");

    expect(await screen.findByText("快捷键已被其他程序占用")).toBeTruthy();
    expect(await screen.findByRole("button", { name: "快捷键：窗口录屏，当前按键：未设置" })).toBeTruthy();
    const saved = calls.find((call) => call.command === "save_shortcuts");
    expect(invokeArgs(saved?.payload).shortcuts).toEqual([
      { action: "snapshot", accelerator: "Alt+Shift+2" },
      { action: "record", accelerator: "Alt+Shift+3" },
    ]);
    // 网页不再自己注册快捷键
    expect(calls.some((call) => call.command.startsWith("plugin:global-shortcut"))).toBe(false);
  });

  it("tells the user which keys could not be registered at startup", async () => {
    renderApp((command) => {
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return capabilities;
      if (command === "get_shortcut_conflicts") return ["Alt+Shift+2"];
      return undefined;
    });

    // 冲突由侧栏的猫说出来，按键写成人读的样子
    expect(await screen.findByText("Alt Shift 2 没能注册，可能被别的程序占用了")).toBeTruthy();
  });
});

describe("capture feedback", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("does not render a screen flash overlay on capture-shot", async () => {
    renderApp((command) => {
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return capabilities;
      if (command === "get_shortcut_conflicts") return [];
      return undefined;
    });
    await screen.findByRole("heading", { name: "历史" });
    const shot = {
      shotId: "shot-1",
      startedAtMs: Date.now(),
      sentAtMs: Date.now(),
      trace: false,
      shutterSound: "crisp" as const,
      customSoundPath: null,
    };

    await act(async () => {
      await emit("capture-shot", shot);
      await emit("capture-shot", shot);
    });

    expect(document.querySelector(".shutter-flash")).toBeNull();
  });

  it("honors the sound setting and does not replay a capture-shot", async () => {
    let starts = 0;
    class CountingAudioContext {
      state = "running";
      currentTime = 0;
      sampleRate = 48_000;
      destination = {};
      resume = vi.fn(async () => {});
      createBuffer(_channels: number, length: number) {
        return { getChannelData: () => new Float32Array(length) };
      }
      createBufferSource() {
        starts += 1;
        return {
          buffer: null,
          connect: (target: unknown) => target,
          start: vi.fn(),
          stop: vi.fn(),
        };
      }
      createBiquadFilter() {
        return { frequency: { value: 0 }, Q: { value: 0 }, connect: (target: unknown) => target };
      }
      createGain() {
        return {
          gain: { setValueAtTime: vi.fn(), exponentialRampToValueAtTime: vi.fn() },
          connect: (target: unknown) => target,
        };
      }
    }
    vi.stubGlobal("AudioContext", CountingAudioContext);
    renderApp((command) => {
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return capabilities;
      if (command === "get_shortcut_conflicts") return [];
      return undefined;
    });
    await screen.findByRole("heading", { name: "历史" });

    const shot = {
      shotId: "shot-a",
      startedAtMs: Date.now(),
      sentAtMs: Date.now(),
      trace: false,
      shutterSound: "crisp" as const,
      customSoundPath: null,
    };
    await act(async () => {
      await emit("capture-shot", shot);
      await emit("capture-shot", shot);
      await emit("capture-shot", { ...shot, shotId: "shot-b", shutterSound: "none" });
    });

    expect(starts).toBe(2);
  });

  it("caches history across page switches without loading flash and invalidates when snapshots change in background", async () => {
    let currentSnapshots = [
      { id: "snap-1", fileName: "1.png", appName: "Alpha", width: 800, height: 600, sizeBytes: 1024, createdAt: 1000 },
    ];
    let delaySnapshots = false;
    renderApp((command) => {
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return capabilities;
      if (command === "get_shortcut_conflicts") return [];
      if (command === "list_snapshots") {
        if (delaySnapshots) {
          return new Promise((resolve) => setTimeout(() => resolve(structuredClone(currentSnapshots)), 60));
        }
        return structuredClone(currentSnapshots);
      }
      if (command === "list_recordings") return [];
      return undefined;
    });

    const user = userEvent.setup();
    expect(await screen.findByRole("button", { name: "标注：Alpha" })).toBeTruthy();

    // 切到「截图与录制」页，再切回「历史」页：即使后台 IPC 慢返回，首帧也直接展示已缓存条目而不退回加载态
    await user.click(screen.getByRole("button", { name: "截图与录制" }));
    await screen.findByRole("heading", { name: "截图与录制" });
    delaySnapshots = true;
    await user.click(screen.getByRole("button", { name: "历史" }));
    expect(screen.queryByText("正在读取历史记录…")).toBeNull();
    expect(screen.getByRole("button", { name: "标注：Alpha" })).toBeTruthy();

    // 在其它页面期间发生后台截图变更时，缓存立即失效，返回历史页后展示最新条目
    delaySnapshots = false;
    await user.click(screen.getByRole("button", { name: "截图与录制" }));
    await screen.findByRole("heading", { name: "截图与录制" });
    currentSnapshots = [
      { id: "snap-2", fileName: "2.png", appName: "Beta", width: 800, height: 600, sizeBytes: 2048, createdAt: 2000 },
    ];
    await act(async () => {
      await emit("snapshots-changed");
    });
    await user.click(screen.getByRole("button", { name: "历史" }));
    expect(await screen.findByRole("button", { name: "标注：Beta" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "标注：Alpha" })).toBeNull();
  });

  it("keeps HistoryPage and its thumbnail img nodes mounted across page switches without recreating images or hijacking Cmd+F", async () => {
    let currentSnapshots = [
      { id: "snap-keep", fileName: "1.png", appName: "Alpha", width: 800, height: 600, sizeBytes: 1024, createdAt: 1000 },
    ];
    renderApp((command) => {
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return capabilities;
      if (command === "get_shortcut_conflicts") return [];
      if (command === "list_snapshots") return structuredClone(currentSnapshots);
      if (command === "list_recordings") return [];
      if (command === "list_prompt_history" || command === "list_saved_prompts") return [];
      return undefined;
    });

    const user = userEvent.setup();
    await screen.findByRole("button", { name: "标注：Alpha" });
    const historyView = document.querySelector<HTMLElement>(".page-history")!;
    const scrollEl = historyView.querySelector<HTMLElement>(".history-scroll")!;
    const imgBefore = historyView.querySelector<HTMLImageElement>(".tile-preview img")!;
    expect(imgBefore).toBeTruthy();
    expect(imgBefore.getAttribute("decoding")).toBe("sync");
    expect(imgBefore.getAttribute("loading")).toBeNull();
    scrollEl.scrollTop = 240;

    // 切到「截图与录制」页：历史页保留挂载但标记 hidden / aria-hidden / inert，且图片节点未销毁
    await user.click(screen.getByRole("button", { name: "截图与录制" }));
    await screen.findByRole("heading", { name: "截图与录制" });
    expect(historyView.hidden).toBe(true);
    expect(historyView.getAttribute("aria-hidden")).toBe("true");
    expect(historyView.hasAttribute("inert")).toBe(true);
    expect(historyView.querySelector(".tile-preview img")).toBe(imgBefore);

    // 切到 Prompt 页并按 Cmd+F：隐藏中的历史页不得抢夺搜索焦点
    await user.click(screen.getByRole("button", { name: "Prompt" }));
    await screen.findByText("还没有 Prompt 记录");
    await user.keyboard("{Meta>}f{/Meta}");
    expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "搜索 Prompt" }));

    // 切回历史页：仍是同一个 <img> DOM 节点，滚动位置也未丢失
    await user.click(screen.getByRole("button", { name: "历史" }));
    expect(historyView.hidden).toBe(false);
    expect(historyView.getAttribute("aria-hidden")).toBeNull();
    expect(historyView.hasAttribute("inert")).toBe(false);
    expect(historyView.querySelector(".tile-preview img")).toBe(imgBefore);
    expect(scrollEl.scrollTop).toBe(240);

    // 后台新增截图时，已有条目仍保持同一个 <img> DOM 节点，仅追加新节点
    await user.click(screen.getByRole("button", { name: "截图与录制" }));
    currentSnapshots = [
      { id: "snap-new", fileName: "2.png", appName: "Gamma", width: 800, height: 600, sizeBytes: 2048, createdAt: 2000 },
      ...currentSnapshots,
    ];
    await act(async () => {
      await emit("snapshots-changed");
    });
    await user.click(screen.getByRole("button", { name: "历史" }));
    expect(await screen.findByRole("button", { name: "标注：Gamma" })).toBeTruthy();
    const alphaTile = screen.getByRole("button", { name: "标注：Alpha" });
    expect(alphaTile.querySelector(".tile-preview img")).toBe(imgBefore);
  });
});

describe("侧栏资料库右键清空与二次确认", () => {
  it("去掉页内工具栏清空按钮，统一通过侧栏右键唤出清空菜单并在空列表时置灰禁用", async () => {
    let snapshots = [
      { id: "snap-1", fileName: "1.png", appName: "Alpha", width: 800, height: 600, sizeBytes: 1024, createdAt: 1000 },
    ];
    let recordings = [
      { id: "rec-managed", fileName: "rec.mp4", appName: "Recorder", sizeBytes: 2048, createdAt: 2000, managed: true },
      { id: "rec-external", fileName: "ext.mp4", appName: "External", sizeBytes: 4096, createdAt: 3000, managed: false },
    ];
    let clipboardEntries = [
      { id: "clip-1", createdAt: 4000, kind: "text" as const, text: "copied note", width: 0, height: 0, hash: "h1" },
    ];
    let promptHistory = [
      { id: "ph-1", createdAt: 5000, template: "默认", original: "原始文本", polished: "润色文本" },
    ];
    const savedPrompts = [
      { id: "saved-1", title: "保留的模板", content: "不应被删除", createdAt: 6000, updatedAt: 6000 },
    ];
    let trashEntries: Array<{
      id: string;
      trashedAt: number;
      kind: "snapshot" | "recording";
      record: Record<string, unknown>;
    }> = [];

    const deletedSnapshots = vi.fn();
    const deletedRecordings = vi.fn();
    const deletedClipboard = vi.fn();
    const deletedPromptHistory = vi.fn();
    const purgedTrash = vi.fn();

    renderApp((command, payload) => {
      if (command === "load_settings") return settings;
      if (command === "platform_capabilities") return { ...capabilities, clipboardHistory: { available: true } };
      if (command === "get_shortcut_conflicts") return [];
      if (command === "list_snapshots") return structuredClone(snapshots);
      if (command === "list_recordings") return structuredClone(recordings);
      if (command === "list_clipboard_history") return structuredClone(clipboardEntries);
      if (command === "list_prompt_history") return structuredClone(promptHistory);
      if (command === "list_saved_prompts") return structuredClone(savedPrompts);
      if (command === "list_trash") return structuredClone(trashEntries);
      if (command === "delete_snapshots") {
        const ids = invokeArgs(payload).ids as string[];
        deletedSnapshots(ids);
        for (const snap of snapshots.filter((item) => ids.includes(item.id))) {
          trashEntries.push({ id: `trash-${snap.id}`, trashedAt: 9000, kind: "snapshot", record: snap });
        }
        snapshots = snapshots.filter((item) => !ids.includes(item.id));
        return;
      }
      if (command === "delete_recordings") {
        const ids = invokeArgs(payload).ids as string[];
        deletedRecordings(ids);
        for (const rec of recordings.filter((item) => ids.includes(item.id))) {
          trashEntries.push({ id: `trash-${rec.id}`, trashedAt: 9001, kind: "recording", record: rec });
        }
        recordings = recordings.filter((item) => !ids.includes(item.id));
        return;
      }
      if (command === "delete_clipboard_history") {
        const ids = invokeArgs(payload).ids as string[];
        deletedClipboard(ids);
        clipboardEntries = clipboardEntries.filter((item) => !ids.includes(item.id));
        return;
      }
      if (command === "delete_prompt_history") {
        const ids = invokeArgs(payload).ids as string[];
        deletedPromptHistory(ids);
        promptHistory = promptHistory.filter((item) => !ids.includes(item.id));
        return;
      }
      if (command === "purge_trash") {
        const ids = invokeArgs(payload).ids as string[];
        purgedTrash(ids);
        trashEntries = trashEntries.filter((item) => !ids.includes(item.id));
        return;
      }
      return undefined;
    });

    const user = userEvent.setup();
    await screen.findByRole("button", { name: "标注：Alpha" });
    const nav = (name: string) => within(screen.getByRole("navigation", { name: "主导航" })).getByRole("button", { name });

    // 非资料库项右键不弹清空菜单
    fireEvent.contextMenu(nav("截图与录制"));
    expect(screen.queryByRole("menu")).toBeNull();

    // 初始回收站为空：右键「回收站」仍弹出紧凑菜单，但「清空回收站」置灰禁用
    fireEvent.contextMenu(nav("回收站"));
    expect(screen.getByRole("menu").classList.contains("side-nav-menu")).toBe(true);
    expect(screen.getByRole<HTMLButtonElement>("menuitem", { name: "清空回收站" }).disabled).toBe(true);
    await user.keyboard("{Escape}");

    // 各页顶栏不再渲染清空按钮
    await user.click(nav("剪贴板"));
    await screen.findByText("copied note");
    expect(screen.queryByRole("button", { name: "清空剪贴板历史" })).toBeNull();
    await user.click(nav("Prompt"));
    await screen.findAllByText("原始文本");
    expect(screen.queryByRole("button", { name: "清空润色历史" })).toBeNull();

    // 停留在「截图与录制」页时，跨页右键清空四个资料库项目均不跳页且有二次确认
    await user.click(nav("截图与录制"));
    await screen.findByRole("heading", { name: "截图与录制" });

    // 1. 右键「历史」→「清空历史」：二次确认取消不执行，确定后仅将受管截图与录屏移入回收站
    fireEvent.contextMenu(nav("历史"));
    await user.click(screen.getByRole("menuitem", { name: "清空历史" }));
    expect(screen.getByRole("heading", { name: "清空历史？" })).toBeTruthy();
    await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "取消" }));
    expect(deletedSnapshots).not.toHaveBeenCalled();

    fireEvent.contextMenu(nav("历史"));
    await user.click(screen.getByRole("menuitem", { name: "清空历史" }));
    await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "清空" }));
    await waitFor(() => expect(deletedSnapshots).toHaveBeenCalledWith(["snap-1"]));
    expect(deletedRecordings).toHaveBeenCalledWith(["rec-managed"]);
    expect(screen.getByRole("heading", { name: "截图与录制" })).toBeTruthy();

    // 受管历史已清空（仅剩外部非受管录屏）：再次右键「历史」，「清空历史」置灰禁用
    fireEvent.contextMenu(nav("历史"));
    expect(screen.getByRole<HTMLButtonElement>("menuitem", { name: "清空历史" }).disabled).toBe(true);
    await user.keyboard("{Escape}");

    // 2. 右键「Prompt」→「清空润色历史」：删除润色历史，保留 Prompt 库模板
    fireEvent.contextMenu(nav("Prompt"));
    await user.click(screen.getByRole("menuitem", { name: "清空润色历史" }));
    expect(screen.getByRole("heading", { name: "清空润色历史？" })).toBeTruthy();
    await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "清空" }));
    await waitFor(() => expect(deletedPromptHistory).toHaveBeenCalledWith(["ph-1"]));
    fireEvent.contextMenu(nav("Prompt"));
    expect(screen.getByRole<HTMLButtonElement>("menuitem", { name: "清空润色历史" }).disabled).toBe(true);
    await user.keyboard("{Escape}");

    // 3. 右键「剪贴板」→「清空剪贴板历史」
    fireEvent.contextMenu(nav("剪贴板"));
    await user.click(await screen.findByRole("menuitem", { name: "清空剪贴板历史" }));
    expect(screen.getByRole("heading", { name: "清空剪贴板历史？" })).toBeTruthy();
    await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "清空" }));
    await waitFor(() => expect(deletedClipboard).toHaveBeenCalledWith(["clip-1"]));

    // 4. 刚才清空历史移入回收站的两项，现在右键「回收站」→「清空回收站」可永久清空
    await waitFor(() => {
      fireEvent.contextMenu(nav("回收站"));
      expect(screen.getByRole<HTMLButtonElement>("menuitem", { name: "清空回收站" }).disabled).toBe(false);
    });
    await user.click(screen.getByRole("menuitem", { name: "清空回收站" }));
    expect(screen.getByRole("heading", { name: "清空回收站？" })).toBeTruthy();
    await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "清空回收站" }));
    await waitFor(() => expect(purgedTrash).toHaveBeenCalledWith(["trash-snap-1", "trash-rec-managed"]));

    // 切到 Prompt 库确认收藏模板完好无损
    await user.click(nav("Prompt"));
    expect(await screen.findByRole("heading", { name: "还没有 Prompt 记录" })).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Prompt 库" }));
    expect(await screen.findByText("保留的模板")).toBeTruthy();
  });
});
