import { emit } from "@tauri-apps/api/event";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { InvokeArgs } from "@tauri-apps/api/core";
import type { RecordingStatus, Settings } from "../types";
import { setupTauriMock } from "../test/tauri";
import { windowPickerLabels } from "../lib/windowList";

const windowList = [
  { id: 73, pid: 4242, appName: "Visual Studio Code", title: "notes.md", minimized: true },
  { id: 74, pid: 4243, appName: "Codex", title: "ChatGPT", minimized: false },
];

const manyWindows = Array.from({ length: 7 }, (_, index) => ({
  id: 100 + index,
  pid: 5000 + index,
  appName: `应用 ${index + 1}`,
  title: `窗口 ${index + 1}`,
  minimized: false,
}));

const originalScrollIntoView = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "scrollIntoView");

afterEach(() => {
  if (originalScrollIntoView) Object.defineProperty(HTMLElement.prototype, "scrollIntoView", originalScrollIntoView);
  else Reflect.deleteProperty(HTMLElement.prototype, "scrollIntoView");
});

type Call = { command: string; payload?: InvokeArgs };

async function renderPalette(handle: (command: string, payload?: InvokeArgs) => unknown) {
  const calls: Call[] = [];
  setupTauriMock((command, payload) => {
    calls.push({ command, payload });
    return handle(command, payload);
  }, { currentWindow: "quick-menu", shouldMockEvents: true });
  vi.resetModules();
  const { QuickMenuWindow } = await import("./QuickMenuWindow");
  render(<QuickMenuWindow />);
  return { calls, user: userEvent.setup() };
}

describe("Lite 快速操作", () => {
  afterEach(() => vi.doUnmock("../lib/edition"));

  it("保留截图和录制，不读取润色设置或显示 Prompt 入口", async () => {
    vi.doMock("../lib/edition", () => ({ LITE: true }));
    const { calls } = await renderPalette((command) => {
      if (command === "platform_capabilities") return { os: "macos", recording: { available: true }, region: { available: true } };
    });
    expect(await screen.findByRole("option", { name: "区域截图" })).toBeTruthy();
    expect(screen.getByRole("option", { name: "窗口录屏" })).toBeTruthy();
    expect(screen.queryByRole("option", { name: /Prompt/ })).toBeNull();
    expect(calls.some(({ command }) => command === "load_settings")).toBe(false);
  });
});

describe("快捷菜单：截取自身主窗口", () => {
  it.each([["区域截图", "region"], ["标注最近截图", "markup"], ["贴出最近截图", "pin"], ["隐藏贴图", "pins"]])(
    "通过桌宠执行%s时无须打开选窗列表", async (label, action) => {
      const { calls, user } = await renderPalette((command) => {
        if (command === "platform_capabilities") return { os: "macos", recording: { available: true }, region: { available: true } };
        if (command === "load_settings") return { shortcuts: [{ action: "markup", accelerator: null }] };
        if (command === "overlay_status") return { pinned: true, visible: true };
      });
      await user.click(await screen.findByRole("option", { name: label }));
      expect(calls.find((call) => call.command === "run_action")?.payload).toEqual({ action, targetId: null });
      expect(calls.some((call) => call.command === "list_capturable_windows")).toBe(false);
    },
  );

  it("没有贴图时也能从标注下方贴出最近截图，找不到截图时给出提示", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "overlay_status") return { pinned: false, visible: false, locked: [] };
      if (command === "run_action") return Promise.reject("请先截一张图");
    });
    const markup = await screen.findByRole("option", { name: "标注最近截图" });
    const pin = screen.getByRole("option", { name: "贴出最近截图" });
    expect(markup.nextElementSibling).toBe(pin);
    expect(screen.queryByRole("option", { name: "显示贴图" })).toBeNull();
    markup.focus();
    await user.keyboard("{ArrowDown}{Enter}");
    expect(calls.find((call) => call.command === "run_action")?.payload).toEqual({ action: "pin", targetId: null });
    expect((await screen.findByRole("status")).textContent).toBe("请先截一张图");
  });

  it("打开菜单后录制状态随快捷键更新，停止操作绑定当前会话", async () => {
    const idle = { phase: "idle", target: null, startedAt: null };
    const { calls, user } = await renderPalette((command) => {
      if (command === "get_recording_status" || command === "stop_recording") return idle;
    });
    await screen.findByRole("option", { name: "窗口录屏" });
    const startedAt = Date.now();
    await act(async () => { await emit("recording-changed", { phase: "recording", target: "Code", startedAt }); });
    await user.click(await screen.findByRole("option", { name: /停止录制.*Code/ }));
    expect(calls.find((call) => call.command === "stop_recording")?.payload).toEqual({ startedAt });
    expect(calls.some((call) => call.command === "start_recording")).toBe(false);
  });

  it("中途回退后停止录制会提示两段的保存位置", async () => {
    const { user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase: "recording", target: "Code", startedAt: 123 };
      if (command === "stop_recording") return { phase: "idle", target: null, startedAt: null, message: "两段均已保存到历史" };
    });
    await user.click(await screen.findByRole("option", { name: /停止录制.*Code/ }));
    expect((await screen.findByRole("status")).textContent).toBe("两段均已保存到历史");
  });

  it.each([
    ["starting", "正在启动窗口录屏…", "recording"],
    ["starting", "正在启动窗口录屏…", "idle"],
    ["saving", "正在停止并保存录像…", "idle"],
  ])("录屏状态 %s 显示「%s」，进入 %s 后清除提示，期间不能排队新录制", async (phase, label, after) => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase, target: null, startedAt: null };
    });
    const row = await screen.findByRole("option", { name: label });
    expect(row.getAttribute("aria-disabled")).toBe("true");
    await user.click(row);
    await user.keyboard("{Enter}");
    expect(calls.some((call) => call.command === "start_recording")).toBe(false);
    expect(screen.queryByText(/选择要录制的窗口/)).toBeNull();
    const live = after === "recording";
    await act(async () => {
      await emit("recording-changed", { phase: after, target: live ? "Code" : null, startedAt: live ? 1 : null });
    });
    expect(screen.getByRole("option", { name: live ? /停止录制.*Code/ : "窗口录屏" })).toBeTruthy();
    expect(screen.queryByText(label)).toBeNull();
  });

  it("设备启动后，命令先于录制事件返回也会显示已开录", async () => {
    let finish!: (status: RecordingStatus) => void;
    const { user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "list_capturable_windows") return windowList;
      if (command === "start_recording") return new Promise<RecordingStatus>((resolve) => { finish = resolve; });
    });
    await act(async () => { await emit("palette-opened", "record"); });
    await user.click(await screen.findByRole("option", { name: /Visual Studio Code/ }));
    await act(async () => { await emit("recording-changed", { phase: "starting", target: null, startedAt: null }); });
    expect(screen.getByText("正在启动窗口录屏…")).toBeTruthy();
    const live = { phase: "recording", target: "Visual Studio Code", startedAt: 123 } satisfies RecordingStatus;
    await act(async () => { finish(live); });
    await act(async () => { await emit("recording-changed", live); });
    expect(screen.getByText("开始录制 Visual Studio Code")).toBeTruthy();
  });

  it("启动命令迟到的成功回包不会覆盖已经停止的录制", async () => {
    let finish!: (status: RecordingStatus) => void;
    const { user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "platform_capabilities") return { os: "linux", displayServer: "Wayland", recording: { available: true } };
      if (command === "start_recording") return new Promise<RecordingStatus>((resolve) => { finish = resolve; });
    });
    await user.click(await screen.findByRole("option", { name: "窗口录屏" }));
    await act(async () => {
      await emit("recording-changed", { phase: "recording", target: "Code", startedAt: 10 });
      await emit("recording-changed", { phase: "idle", target: null, startedAt: null });
      finish({ phase: "recording", target: "Code", startedAt: 10 });
    });
    expect(screen.getByRole("option", { name: "窗口录屏" })).toBeTruthy();
    expect(screen.queryByText(/开始录制 Code/)).toBeNull();
  });

  it.each([false, true])("长截图只在平台能力 enabled=%s 时出现并调用既有动作", async (enabled) => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "platform_capabilities") return { os: "linux", displayServer: "X11", recording: { available: true }, scrolling: { available: enabled } };
      return undefined;
    });
    await screen.findByRole("option", { name: "窗口截图" });
    if (!enabled) {
      expect(screen.queryByRole("option", { name: /长截图/ })).toBeNull();
      expect(calls.some((call) => call.command === "run_action")).toBe(false);
      return;
    }
    const option = await screen.findByRole("option", { name: /长截图/ });
    await user.click(option);
    expect(calls.filter((call) => call.command === "run_action")).toEqual([
      expect.objectContaining({ payload: { action: "scrolling", targetId: null } }),
    ]);
  });

  it.each([
    ["macos", "AppKit"],
    ["windows", "Win32"],
    ["linux", "Wayland"],
  ] as const)("长截图在 %s / %s 上隐藏", async (os, displayServer) => {
    const { calls } = await renderPalette((command) => {
      if (command === "platform_capabilities") return { os, displayServer, recording: { available: true }, scrolling: os === "linux" ? { available: false } : undefined };
      return undefined;
    });
    await screen.findByRole("option", { name: "窗口截图" });
    expect(screen.queryByRole("option", { name: /长截图/ })).toBeNull();
    expect(calls.some((call) => call.command === "run_action")).toBe(false);
  });

  it("默认选中窗口录屏，方向键按快捷键页的顺序移到窗口截图、区域截图", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "platform_capabilities") return { os: "macos", displayServer: "desktop", recording: { available: true }, region: { available: true } };
    });
    const region = await screen.findByRole("option", { name: "区域截图" });
    expect(screen.queryByRole("option", { name: "全屏截图" })).toBeNull();
    expect(screen.getByRole("option", { selected: true }).textContent).toBe("窗口录屏");
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("option", { selected: true }).textContent).toBe("窗口截图");
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("option", { selected: true })).toBe(region);
    expect(screen.queryByRole("option", { name: /长截图/ })).toBeNull();
    await user.keyboard("{Enter}");
    expect(calls.find((call) => call.command === "run_action")?.payload).toEqual({ action: "region", targetId: null });
  });

  it("即使已绑定快捷键，菜单也只显示动作名称和录制时长", async () => {
    const { calls } = await renderPalette((command) => {
      if (command === "platform_capabilities") return { os: "linux", displayServer: "X11", recording: { available: true }, region: { available: true }, scrolling: { available: true } };
      if (command === "load_settings") return {
        shortcuts: ["snapshot", "region", "scrolling", "record", "markup", "pin", "pins", "prompts", "polish"]
          .map((action, index) => ({ action, accelerator: "Alt+Shift+" + index })),
      };
      if (command === "overlay_status") return { pinned: true, visible: true, locked: ["a"] };
      if (command === "get_shortcut_conflicts") return ["Alt+Shift+1"];
    });
    await screen.findByRole("option", { name: "长截图" });
    expect(screen.getAllByRole("option").map((row) => row.textContent)).toEqual([
      "窗口录屏", "窗口截图", "区域截图", "长截图", "标注最近截图", "贴出最近截图", "解锁全部贴图", "隐藏贴图", "润色 Prompt", "Prompt 库",
    ]);
    expect(calls.some((call) => call.command === "get_shortcut_conflicts")).toBe(false);
    await act(async () => { await emit("recording-changed", { phase: "recording", target: "Code", startedAt: Date.now() }); });
    const stop = await screen.findByRole("option", { name: /^停止录制 · Code [0-9]+:[0-9]+$/ });
    expect(screen.getAllByRole("option")[0]).toBe(stop);
    expect(stop).toHaveProperty("title", "停止录制 · Code");
  });

  it.each([false, true])("录屏不可用时隐藏开始入口，已有录制 active=%s 仍能停止", async (active) => {
    const { user, calls } = await renderPalette((command) => {
      if (command === "platform_capabilities") return { os: "linux", displayServer: "Wayland", recording: { available: false } };
      if (command === "get_recording_status") return { phase: active ? "recording" : "idle", target: active ? "Code" : null, startedAt: active ? Date.now() : null };
      if (command === "stop_recording") return { phase: "idle", target: null, startedAt: null };
      return undefined;
    });
    await screen.findByRole("option", { name: "Prompt 库" });
    expect(screen.queryByRole("option", { name: "窗口录屏" })).toBeNull();
    if (active) {
      await user.click(await screen.findByRole("option", { name: /停止录制/ }));
      expect(calls.filter((call) => call.command === "stop_recording")).toHaveLength(1);
    } else {
      expect(screen.queryByRole("option", { name: /停止录制/ })).toBeNull();
      expect(screen.getByRole("option", { name: "窗口截图", selected: true })).toBeTruthy();
      await user.keyboard("{ArrowUp}");
      expect(screen.getByRole("option", { name: "Prompt 库" }).getAttribute("aria-selected")).toBe("true");
    }
  });

  it("Linux Wayland 下点击录屏直接交给系统门户选源，不先展开空的 X11 窗口列表", async () => {
    const { user, calls } = await renderPalette((command) => {
      if (command === "platform_capabilities") return { os: "linux", displayServer: "Wayland", recording: { available: true }, scrolling: { available: false } };
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "list_capturable_windows") return [];
      if (command === "start_recording") return { phase: "recording", target: "屏幕录制", startedAt: Date.now() };
      return undefined;
    });
    await user.click(await screen.findByRole("option", { name: "窗口录屏" }));
    await waitFor(() => {
      expect(calls.find((call) => call.command === "start_recording")?.payload).toEqual({ targetId: null });
    });
    expect(screen.queryByText("选择要录制的窗口")).toBeNull();
  });

  it.each([
    ["窗口截图", "run_action", { action: "capture", targetId: 75 }],
    ["窗口录屏", "start_recording", { targetId: 75 }],
  ] as const)("选择应用快照进行%s时使用它的明确窗口 id", async (label, commandName, payload) => {
    const ownMain = { id: 75, pid: 4244, appName: "snapshot", title: "应用快照", minimized: false };
    const { calls, user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "list_capturable_windows") return [...windowList, ownMain];
      if (command === "run_action") return "已复制 snapshot";
      if (command === "start_recording") return { phase: "recording", target: "snapshot", startedAt: 123 };
      return undefined;
    });
    await user.click(await screen.findByRole("option", { name: label }));
    await user.click(await screen.findByRole("option", { name: /snapshot.*应用快照/i }));
    await waitFor(() => {
      expect(calls.find((call) => call.command === commandName)?.payload).toEqual(payload);
    });
  });
});

describe("快捷菜单：macOS 屏幕录制授权", () => {
  it("区域截图的授权页按 Esc 收起，不会跳到选窗列表或请求授权", async () => {
    const { calls, user } = await renderPalette(() => undefined);
    await act(async () => { await emit("palette-opened", "region"); });
    await screen.findByRole("alert");
    expect(screen.queryByRole("button", { name: "返回" })).toBeNull();
    await user.keyboard("{Escape}");
    expect(calls.filter((call) => call.command === "hide_quick_menu")).toHaveLength(1);
    expect(calls.some((call) => ["authorize_screen_capture", "list_capturable_windows", "run_action"].includes(call.command))).toBe(false);
  });

  it("区域截图缺少权限时沿用原面板，授权后继续框选", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "authorize_screen_capture") return true;
    });
    await screen.findByRole("option", { name: "窗口截图" });
    await act(async () => { await emit("palette-opened", "region"); });
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(calls.some((call) => call.command === "authorize_screen_capture")).toBe(false);
    await user.click(screen.getByRole("button", { name: "打开系统设置" }));
    expect(calls.find((call) => call.command === "run_action")?.payload).toEqual({ action: "region", targetId: null });
    expect(calls.some((call) => call.command === "list_capturable_windows")).toBe(false);
  });

  const permissionError = {
    kind: "screenCapturePermission",
    message: "需要「屏幕录制」权限才能读取和截取窗口",
  };

  it.each(["窗口截图", "窗口录屏"])("%s 无权限时显示原因和授权入口，不显示空窗口列表", async (label) => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "list_capturable_windows") throw permissionError;
      if (command === "authorize_screen_capture") return false;
      return undefined;
    });
    await user.click(await screen.findByRole("option", { name: label }));
    expect((await screen.findByRole("alert")).textContent).toBe(permissionError.message);
    expect(screen.queryByText("没有找到可用的窗口")).toBeNull();
    expect(screen.getByText(/若已开启仍无法读取/)).toBeTruthy();
    expect(screen.getByText(/移除旧的应用快照，再添加「应用程序」中的 snapshot.app/)).toBeTruthy();
    expect(calls.some((call) => call.command === "authorize_screen_capture")).toBe(false);
    await user.click(screen.getByRole("button", { name: "打开系统设置" }));
    await waitFor(() => expect(calls.some((call) => call.command === "authorize_screen_capture")).toBe(true));
    expect(screen.getByRole("button", { name: "重新读取" })).toBeTruthy();
  });

  it("开启授权后重新读取真实窗口，选择后使用明确的窗口 id", async () => {
    let granted = false;
    const { calls, user } = await renderPalette((command) => {
      if (command === "list_capturable_windows") {
        if (!granted) throw permissionError;
        return windowList;
      }
      return undefined;
    });
    await user.click(await screen.findByRole("option", { name: "窗口截图" }));
    await screen.findByRole("alert");
    granted = true;
    await user.click(screen.getByRole("button", { name: "重新读取" }));
    await user.click(await screen.findByRole("option", { name: /Visual Studio Code/ }));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(calls.find((call) => call.command === "run_action")?.payload).toEqual({ action: "capture", targetId: 73 });
  });

  it("授权命令返回成功时自动重读，不必再次点按钮", async () => {
    let granted = false;
    const { user } = await renderPalette((command) => {
      if (command === "list_capturable_windows") {
        if (!granted) throw permissionError;
        return windowList;
      }
      if (command === "authorize_screen_capture") return (granted = true);
      return undefined;
    });
    await user.click(await screen.findByRole("option", { name: "窗口录屏" }));
    await user.click(await screen.findByRole("button", { name: "打开系统设置" }));
    expect(await screen.findByRole("option", { name: /Visual Studio Code/ })).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("授权入口支持键盘回车，打开失败后保留说明并允许重试", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "list_capturable_windows") throw permissionError;
      if (command === "authorize_screen_capture") throw "无法打开系统设置，请手动打开「屏幕录制」设置";
      return undefined;
    });
    await user.click(await screen.findByRole("option", { name: "窗口截图" }));
    const button = await screen.findByRole("button", { name: "打开系统设置" });
    button.focus();
    await user.keyboard("{Enter}");
    expect((await screen.findByRole("status")).textContent).toBe("无法打开系统设置，请手动打开「屏幕录制」设置");
    expect(calls.filter((call) => call.command === "authorize_screen_capture")).toHaveLength(1);
    expect(screen.getByRole("alert").textContent).toBe(permissionError.message);
    expect(button.hasAttribute("disabled")).toBe(false);
  });

  it("等待授权时返回菜单，晚到的授权结果不会重新打开窗口列表", async () => {
    let finishAuthorization!: (granted: boolean) => void;
    const { calls, user } = await renderPalette((command) => {
      if (command === "list_capturable_windows") throw permissionError;
      if (command === "authorize_screen_capture") {
        return new Promise<boolean>((resolve) => { finishAuthorization = resolve; });
      }
      return undefined;
    });
    await user.click(await screen.findByRole("option", { name: "窗口截图" }));
    await user.click(await screen.findByRole("button", { name: "打开系统设置" }));
    await user.keyboard("{Escape}");
    expect(await screen.findByRole("option", { name: "窗口截图" })).toBeTruthy();
    await act(async () => finishAuthorization(true));
    expect(screen.getByRole("option", { name: "窗口截图" })).toBeTruthy();
    expect(calls.filter((call) => call.command === "list_capturable_windows")).toHaveLength(1);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("其它枚举错误保留原始原因，不误报没有窗口或显示授权入口", async () => {
    const { user } = await renderPalette((command) => {
      if (command === "list_capturable_windows") throw { kind: "enumeration", message: "读取窗口失败" };
      return undefined;
    });
    await user.click(await screen.findByRole("option", { name: "窗口截图" }));
    expect((await screen.findByRole("status")).textContent).toBe("读取窗口失败");
    expect(screen.queryByText("没有找到可用的窗口")).toBeNull();
    expect(screen.queryByRole("button", { name: "打开系统设置" })).toBeNull();
  });
});

describe("快捷菜单：录制", () => {
  it("选「录制」先列窗口，点哪个就录哪个", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null } satisfies RecordingStatus;
      if (command === "list_capturable_windows") return windowList;
      if (command === "start_recording") return { phase: "recording", target: "Visual Studio Code", startedAt: 123 } satisfies RecordingStatus;
      return undefined;
    });

    await user.click(await screen.findByRole("option", { name: "窗口录屏" }));
    expect(await screen.findByRole("listbox", { name: "选择要录制的窗口" })).toBeTruthy();
    expect(screen.getByText("已最小化")).toBeTruthy();
    expect(screen.getByText("ChatGPT")).toBeTruthy();
    await user.click(await screen.findByRole("option", { name: /Visual Studio Code/ }));
    expect(await screen.findByText("开始录制 Visual Studio Code")).toBeTruthy();

    await waitFor(() => {
      expect(calls.find((call) => call.command === "start_recording")?.payload).toEqual({ targetId: 73 });
    });
  });

  it("正在录时那一行变成停止，点了直接停，不再列窗口", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase: "recording", target: "Visual Studio Code", startedAt: 123 } satisfies RecordingStatus;
      if (command === "stop_recording") return { phase: "idle", target: null, startedAt: null } satisfies RecordingStatus;
      return undefined;
    });

    await user.click(await screen.findByRole("option", { name: /停止录制 · Visual Studio Code/ }));
    // 录屏进历史后不再弹「已保存」，直接收起快捷菜单
    await waitFor(() => expect(calls.some((call) => call.command === "hide_quick_menu")).toBe(true));
    expect(screen.queryByText("录制已保存")).toBeNull();

    expect(calls.find((call) => call.command === "stop_recording")?.payload).toEqual({ startedAt: 123 });
    expect(calls.some((call) => call.command === "list_capturable_windows")).toBe(false);
    expect(screen.queryByRole("listbox", { name: "选择要录制的窗口" })).toBeNull();
  });

  it("窗口枚举完成前保留菜单，完成后直接切到稳定高度的列表", async () => {
    let finishWindows!: (windows: typeof windowList) => void;
    const { user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "list_capturable_windows") {
        return new Promise<typeof windowList>((resolve) => {
          finishWindows = resolve;
        });
      }
      return undefined;
    });

    await user.click(await screen.findByRole("option", { name: "窗口录屏" }));
    expect(screen.getByRole("listbox", { name: "动作" })).toBeTruthy();
    expect(screen.queryByRole("listbox", { name: "选择要录制的窗口" })).toBeNull();

    await act(async () => finishWindows(windowList));
    const list = await screen.findByRole("listbox", { name: "选择要录制的窗口" });
    expect(screen.queryByRole("listbox", { name: "动作" })).toBeNull();
    expect(list.querySelectorAll('[role="option"]')).toHaveLength(windowList.length);
  });

  it("超过 4 个窗口时保留完整列表，键盘选择会滚动到当前应用", async () => {
    const scrollIntoView = vi.fn();
    Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
      configurable: true,
      value: scrollIntoView,
    });
    const { user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "list_capturable_windows") return manyWindows;
      return undefined;
    });

    await user.click(await screen.findByRole("option", { name: "窗口录屏" }));
    const list = await screen.findByRole("listbox", { name: "选择要录制的窗口" });
    expect(list.classList.contains("palette-windows")).toBe(true);
    expect(list.querySelectorAll('[role="option"]')).toHaveLength(7);

    await user.keyboard("{ArrowDown}{ArrowDown}{ArrowDown}{ArrowDown}{ArrowDown}");
    expect(screen.getByRole("option", { name: /应用 6/ }).getAttribute("aria-selected")).toBe("true");
    expect(scrollIntoView).toHaveBeenCalledWith({ block: "nearest" });
  });
});

describe("窗口名称", () => {
  it("用 ChatGPT 标题代替 Store 包里的 Codex 进程名，并隐藏重复标题", () => {
    expect(windowPickerLabels({ appName: "Codex", title: "ChatGPT" })).toEqual({ name: "ChatGPT", title: "" });
    expect(windowPickerLabels({ appName: "微信", title: "微信" })).toEqual({ name: "微信", title: "" });
    expect(windowPickerLabels({ appName: "Chrome", title: "GitHub" })).toEqual({ name: "Chrome", title: "GitHub" });
  });
});

describe("快捷菜单：Prompt 库", () => {
  it("可以直接从右键宠物的菜单打开 Prompt 库", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      return undefined;
    });
    await user.click(await screen.findByRole("option", { name: /Prompt 库/ }));
    await waitFor(() => expect(calls.some((call) => call.command === "show_prompt_library")).toBe(true));
  });
});

describe("快捷菜单：精简菜单", () => {
  it("不显示搜索框和打开主窗口入口，窗口选择也不带搜索框", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "list_capturable_windows") return windowList;
      return undefined;
    });

    expect(await screen.findByRole("option", { name: "润色 Prompt" })).toBeTruthy();
    expect(screen.queryByText("快速操作")).toBeNull();
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.queryByRole("option", { name: "打开主窗口" })).toBeNull();
    expect(calls.some((call) => call.command === "show_main_window")).toBe(false);

    await user.click(screen.getByRole("option", { name: "窗口截图" }));
    expect(await screen.findByRole("listbox", { name: "选择要截取的窗口" })).toBeTruthy();
    expect(screen.queryByRole("textbox")).toBeNull();
  });
});

describe("快捷菜单：窗口大小", () => {
  /** 只记下在观察谁；什么时候回调由测试决定（jsdom 没有布局，也没有 ResizeObserver） */
  class FakeResizeObserver {
    static live = new Set<FakeResizeObserver>();
    targets = new Set<Element>();
    constructor(private callback: ResizeObserverCallback) {
      FakeResizeObserver.live.add(this);
    }
    observe(target: Element) {
      this.targets.add(target);
    }
    unobserve(target: Element) {
      this.targets.delete(target);
    }
    disconnect() {
      this.targets.clear();
      FakeResizeObserver.live.delete(this);
    }
    /** 相当于浏览器排完版后通知：旧面板被移走、新面板量好，都会走到这里 */
    static notifyAll() {
      for (const observer of [...FakeResizeObserver.live]) {
        if (observer.targets.size) observer.callback([], observer as unknown as ResizeObserver);
      }
    }
  }

  it("每次打开都量新挂上的面板，旧面板移走时不会把窗口缩到最小", async () => {
    FakeResizeObserver.live.clear();
    vi.stubGlobal("ResizeObserver", FakeResizeObserver);
    let panelHeight = 168;
    // 面板在页面里时有高度，被移出页面后是 0（浏览器里就是这样）
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (this: HTMLElement) {
      return this.isConnected && this.classList.contains("palette") ? panelHeight : 0;
    });

    const { calls } = await renderPalette(() => undefined);
    // 面板上下各留 12px 透明边距
    const heights = () =>
      calls.filter((call) => call.command === "resize_quick_menu").map((call) => (call.payload as { height: number }).height);
    await waitFor(() => expect(heights()).toContain(168 + 24));

    const firstPanel = document.querySelector(".palette");
    const { emit } = await import("@tauri-apps/api/event");
    await emit("palette-opened");
    await waitFor(() => expect(document.querySelector(".palette")).not.toBe(firstPanel));

    // 新面板更高（比如开着录制时那一行多了时长）：窗口要跟着变高
    panelHeight = 200;
    FakeResizeObserver.notifyAll();
    await waitFor(() => expect(heights().at(-1)).toBe(200 + 24));
    expect(heights().every((height) => height >= 168 + 24)).toBe(true);
    vi.unstubAllGlobals();
  });

  it("菜单与窗口列表按各自密度定宽，切页按包裹后的尺寸只更新一次原生窗口", async () => {
    // jsdom 没有布局：宽度取外层视图宽度，高度按当前正文模拟恰好包裹
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("palette") ? parseFloat((this.parentElement as HTMLElement).style.width) || 0 : 0;
    });
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (this: HTMLElement) {
      if (!this.isConnected || !this.classList.contains("palette")) return 0;
      return this.querySelector(".palette-windows") ? 140 : 168;
    });
    const { calls, user } = await renderPalette((command) => (command === "list_capturable_windows" ? windowList : undefined));
    const sizes = () =>
      calls
        .filter((call) => call.command === "resize_quick_menu")
        .map((call) => call.payload as { width: number; height: number });
    // 面板宽高 + 四周各 12
    await waitFor(() => expect(sizes().at(-1)).toEqual({ width: 176 + 24, height: 168 + 24 }));
    const callsBeforeSwitch = sizes().length;

    await user.click(await screen.findByRole("option", { name: "窗口截图" }));
    expect(await screen.findByRole("listbox", { name: "选择要截取的窗口" })).toBeTruthy();
    await waitFor(() => expect(sizes().at(-1)).toEqual({ width: 280 + 24, height: 140 + 24 }));
    expect(sizes()).toHaveLength(callsBeforeSwitch + 1);

    await user.keyboard("{Escape}");
    await waitFor(() => expect(sizes().at(-1)).toEqual({ width: 176 + 24, height: 168 + 24 }));
    expect(sizes()).toHaveLength(callsBeforeSwitch + 2);
  });

  it("超过五项的菜单按实际高度包裹且不依赖设置异步加载，最后一项不被裁掉", async () => {
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("palette") ? parseFloat((this.parentElement as HTMLElement).style.width) || 0 : 0;
    });
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (this: HTMLElement) {
      if (!this.isConnected || !this.classList.contains("palette")) return 0;
      const menu = this.querySelector(".palette-menu");
      return menu ? menu.querySelectorAll(".palette-item").length * 32 + 8 : 140;
    });
    let resolveSettings!: (value: unknown) => void;
    const { calls } = await renderPalette((command) => {
      if (command === "platform_capabilities") {
        return { os: "linux", displayServer: "X11", recording: { available: true }, region: { available: true }, scrolling: { available: true } };
      }
      if (command === "load_settings") {
        return new Promise((resolve) => { resolveSettings = resolve; });
      }
      return undefined;
    });
    await screen.findByRole("option", { name: "长截图" });
    const rows = screen.getAllByRole("option");
    expect(rows.length).toBeGreaterThan(5);
    expect(rows.at(-1)?.textContent).toBe("Prompt 库");
    const expectedHeight = rows.length * 32 + 8 + 24;
    const sizes = () => calls.filter((call) => call.command === "resize_quick_menu");
    await waitFor(() => expect(sizes().at(-1)?.payload).toMatchObject({ height: expectedHeight }));
    await act(async () => resolveSettings({ shortcuts: [{ action: "markup", accelerator: null }] }));
    expect(screen.getAllByRole("option")).toHaveLength(rows.length);
    expect(sizes().at(-1)?.payload).toMatchObject({ height: expectedHeight });
  });

  it("隐藏后改为显示贴图，保留同一个贴图切换动作", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "overlay_status") return { pinned: true, visible: true, locked: [] };
    });
    await screen.findByRole("option", { name: "隐藏贴图" });
    await act(async () => {
      await emit("overlays-changed", { pinned: true, visible: false, locked: ["pin-1", "pin-2"] });
    });
    expect(screen.queryByRole("option", { name: "隐藏贴图" })).toBeNull();
    await user.click(await screen.findByRole("option", { name: "显示贴图" }));
    expect(calls.find((call) => call.command === "run_action")?.payload).toEqual({ action: "pins", targetId: null });
  });

  it("only shows unlock while at least one pin is click-through", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "overlay_status") return { pinned: true, visible: true, locked: [] };
    });
    await screen.findByRole("option", { name: "隐藏贴图" });
    expect(screen.queryByRole("option", { name: "解锁全部贴图" })).toBeNull();
    await act(async () => { await emit("overlays-changed", { pinned: true, visible: true, locked: ["pin-2"] }); });
    await user.click(await screen.findByRole("option", { name: "解锁全部贴图" }));
    expect(calls.find((call) => call.command === "run_action")?.payload).toEqual({ action: "unlock-pins", targetId: null });
  });

  it("贴图关闭推送 overlays-changed 后，再次呼出快捷菜单首帧即按新行数测量，无残留行跳变", async () => {
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("palette") ? parseFloat((this.parentElement as HTMLElement).style.width) || 0 : 0;
    });
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (this: HTMLElement) {
      if (!this.isConnected || !this.classList.contains("palette")) return 0;
      const menu = this.querySelector(".palette-menu");
      return menu ? menu.querySelectorAll(".palette-item").length * 32 + 8 : 140;
    });
    let pinned = true;
    const { calls } = await renderPalette((command) => {
      if (command === "platform_capabilities") return { os: "macos", recording: { available: true }, region: { available: true } };
      if (command === "overlay_status") return pinned ? { pinned: true, visible: true } : new Promise(() => {});
      return undefined;
    });
    await screen.findByRole("option", { name: "隐藏贴图" });
    const rowsWithPin = screen.getAllByRole("option").length;
    pinned = false;
    await act(async () => {
      await emit("overlays-changed", { pinned: false, visible: false });
    });
    const beforeOpen = calls.filter((c) => c.command === "resize_quick_menu").length;
    await act(async () => {
      await emit("palette-opened");
    });
    expect(screen.queryByRole("option", { name: /贴图/ })).toBeNull();
    expect(screen.getAllByRole("option")).toHaveLength(rowsWithPin - 1);
    const openResizes = calls.filter((c) => c.command === "resize_quick_menu").slice(beforeOpen);
    expect(openResizes).toEqual([{ command: "resize_quick_menu", payload: { width: 176 + 24, height: (rowsWithPin - 1) * 32 + 8 + 24 } }]);
  });

  it("面板始终保持纯白底色，不受深色主题覆盖", async () => {
    const paletteStyles = (await import("../styles/quick-menu.css?raw")).default;
    document.documentElement.dataset.theme = "dark";
    try {
      await renderPalette(() => undefined);
      render(<style>{paletteStyles}</style>);
      const dialog = await screen.findByRole("dialog", { name: "应用快照快捷菜单" });
      expect(getComputedStyle(dialog).backgroundColor).toBe("rgb(255, 255, 255)");
    } finally {
      delete document.documentElement.dataset.theme;
    }
  });
});

describe("快捷菜单：润色", () => {
  const settings = {
    baseUrl: "https://api.example.com",
    model: "demo-model",
    hasApiKey: true,
    templates: [
      { id: "a", name: "默认规则", content: "", builtin: true },
      { id: "b", name: "代码修改任务", content: "", builtin: false },
    ],
    activeTemplateId: "a",
    selectedAppearanceId: "app-icon",
    petAssets: [],
    shortcuts: [],
  } as unknown as Settings;

  it("点润色读取剪贴板；Tab 换规则重来；回车复制并收起", async () => {
    const { calls, user } = await renderPalette((command, payload) => {
      if (command === "load_settings") return settings;
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "read_clipboard_text") return "帮我把历史页按日期分组";
      if (command === "polish_text") {
        const args = payload as { text: string; templateId: string };
        return `【${args.templateId}】${args.text}`;
      }
      return undefined;
    });

    // 等设置读到（润色要用到当前规则）
    await waitFor(() => expect(calls.some((call) => call.command === "load_settings")).toBe(true));
    await user.click(screen.getByRole("option", { name: "润色 Prompt" }));

    expect(await screen.findByText("【a】帮我把历史页按日期分组")).toBeTruthy();
    await user.keyboard("{Tab}");
    expect(await screen.findByText("【b】帮我把历史页按日期分组")).toBeTruthy();

    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(calls.find((call) => call.command === "copy_text")?.payload).toEqual({ text: "【b】帮我把历史页按日期分组" });
    });
    expect(calls.some((call) => call.command === "hide_quick_menu")).toBe(true);
  });

  it("没配模型时不发请求，直接说去哪里填", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "load_settings") return { ...settings, baseUrl: "", model: "" };
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "read_clipboard_text") return "帮我把历史页按日期分组";
      return undefined;
    });

    await waitFor(() => expect(calls.some((call) => call.command === "load_settings")).toBe(true));
    await user.click(screen.getByRole("option", { name: "润色 Prompt" }));

    expect(await screen.findByText(/Prompt 页的设置/)).toBeTruthy();
    expect(calls.some((call) => call.command === "polish_text")).toBe(false);
  });

  it("开启自动复制后，成功结果直接写入剪贴板", async () => {
    localStorage.setItem("snapshot-auto-copy", "1");
    const { calls, user } = await renderPalette((command) => {
      if (command === "load_settings") return settings;
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "read_clipboard_text") return "原始提示";
      if (command === "polish_text") return "润色结果";
      return undefined;
    });
    await waitFor(() => expect(calls.some((call) => call.command === "load_settings")).toBe(true));
    await user.click(screen.getByRole("option", { name: "润色 Prompt" }));
    await waitFor(() => {
      expect(calls.find((call) => call.command === "copy_text")?.payload).toEqual({ text: "润色结果" });
    });
  });

  it("重试请求进行中按 Enter 不会复制旧结果", async () => {
    let finishSecond!: (value: string) => void;
    let runs = 0;
    const { calls, user } = await renderPalette((command) => {
      if (command === "load_settings") return settings;
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "read_clipboard_text") return "原始提示";
      if (command === "polish_text") {
        runs += 1;
        if (runs === 1) return "旧结果";
        return new Promise<string>((resolve) => { finishSecond = resolve; });
      }
      return undefined;
    });
    await waitFor(() => expect(calls.some((call) => call.command === "load_settings")).toBe(true));
    await user.click(screen.getByRole("option", { name: "润色 Prompt" }));
    await screen.findByText("旧结果");
    await user.keyboard("{Tab}");
    await waitFor(() => expect(runs).toBe(2));
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Enter" });
    expect(calls.some((call) => call.command === "copy_text")).toBe(false);
    await act(async () => { finishSecond("新结果"); });
    expect(await screen.findByText("新结果")).toBeTruthy();
  });
});

describe("快捷菜单：窗口列表秒开", () => {
  function deferred<T>() {
    let resolve!: (value: T) => void;
    const promise = new Promise<T>((res) => {
      resolve = res;
    });
    return { promise, resolve };
  }

  it("再次打开时立刻给上一次的列表，后台重读；旧列表里已关的窗口确认后提示，不去截它", async () => {
    let next: ReturnType<typeof deferred<typeof windowList>> | null = null;
    const { calls, user } = await renderPalette((command) => {
      if (command === "get_recording_status") return { phase: "idle", target: null, startedAt: null };
      if (command === "run_action") return "ok";
      if (command !== "list_capturable_windows") return undefined;
      return next ? next.promise : windowList;
    });
    const listCalls = () => calls.filter((call) => call.command === "list_capturable_windows").length;
    await user.click(await screen.findByRole("option", { name: "窗口截图" }));
    await screen.findByRole("listbox", { name: "选择要截取的窗口" });
    expect(listCalls()).toBe(1);

    // 下一次呼出菜单：一出来就预取；读得慢也不挡着切到列表
    next = deferred<typeof windowList>();
    const now = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 60_000);
    const { emit } = await import("@tauri-apps/api/event");
    await act(async () => {
      await emit("palette-opened");
    });
    await waitFor(() => expect(listCalls()).toBe(2));
    await user.click(await screen.findByRole("option", { name: "窗口截图" }));
    expect(screen.getByRole("listbox", { name: "选择要截取的窗口" })).toBeTruthy();
    expect(screen.getAllByRole("option")).toHaveLength(windowList.length);
    expect(listCalls()).toBe(2);

    await user.click(screen.getByRole("option", { name: /Visual Studio Code/ }));
    expect(calls.some((call) => call.command === "run_action")).toBe(false);
    await act(async () => next!.resolve([windowList[1]]));
    expect(await screen.findByText("这个窗口已经关闭，请重新选择")).toBeTruthy();
    expect(calls.some((call) => call.command === "run_action")).toBe(false);
    await waitFor(() => expect(screen.getAllByRole("option")).toHaveLength(1));
    now.mockRestore();
  });

  it.each([
    ["窗口截图", "选择要截取的窗口"],
    ["窗口录屏", "选择要录制的窗口"],
  ])("%s 的选窗页隐藏 Esc 提示，按 Esc 仍然回到菜单", async (label, title) => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "list_capturable_windows") return windowList;
    });
    await user.click(await screen.findByRole("option", { name: label }));
    await screen.findByRole("listbox", { name: title });
    expect(screen.getByRole("button", { name: "返回" })).toBeTruthy();
    expect(screen.queryByText(/esc/i)).toBeNull();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("option", { name: label })).toBeTruthy();
    expect(calls.some((call) => call.command === "hide_quick_menu")).toBe(false);
  });

  it("通过窗口截图或窗口录屏快捷键直接呼出时进入选窗列表，按 Esc 直接关闭而不退回主菜单", async () => {
    const { calls, user } = await renderPalette((command) => {
      if (command === "list_capturable_windows") return windowList;
      if (command === "start_recording") return { phase: "recording", target: "Visual Studio Code", startedAt: 42 };
    });

    await act(async () => {
      await emit("palette-opened", "capture");
    });
    await screen.findByRole("listbox", { name: "选择要截取的窗口" });
    expect(screen.queryByRole("button", { name: "返回" })).toBeNull();
    await user.keyboard("{Escape}");
    expect(calls.some((call) => call.command === "hide_quick_menu")).toBe(true);

    await act(async () => {
      await emit("palette-opened", "record");
    });
    await screen.findByRole("listbox", { name: "选择要录制的窗口" });
    expect(screen.queryByRole("button", { name: "返回" })).toBeNull();
    await user.click(screen.getByRole("option", { name: /Visual Studio Code/ }));
    expect(calls.find((call) => call.command === "start_recording")?.payload).toEqual({ targetId: windowList[0].id });
    expect(screen.queryByRole("option", { name: "区域截图" })).toBeNull();
  });
});
