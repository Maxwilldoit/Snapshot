import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createPageCache } from "../app/pageCache";
import { AppContext, type AppContextValue } from "../app/context";
import { SideNav } from "../app/Shell";
import { invokeArgs, setupTauriMock } from "../test/tauri";
import type { ClipboardHistoryEntry, Settings } from "../types";
import { ClipboardPage } from "./ClipboardPage";
import "../styles/main-window.css";

const settings: Settings = {
  baseUrl: "",
  model: "",
  hasApiKey: false,
  templates: [],
  activeTemplateId: "builtin-default",
  selectedAppearanceId: "app-icon",
  petAssets: [],
  petScale: 100,
  shortcuts: [],
  snapshotFormat: "png",
  saveDir: "",
  recordingDir: "",
  shutterSound: "none",
  customSoundPath: null,
  launchOnBoot: false,
  includeCursor: false,
  recordSystemAudio: false,
  recordMicrophone: false,
};

const context: AppContextValue = {
  pageCache: createPageCache(),
  settings,
  onSaved: () => {},
  notify: () => {},
  notice: null,
  dismissNotice: () => {},
  conflicts: [],
  setConflicts: () => {},
  caps: null,
  recording: { phase: "idle", target: null, startedAt: null },
  page: "clipboard",
  navigate: () => {},
  pendingPreviewId: null,
  consumePreviewId: () => {},
};

describe("ClipboardPage performance, search, and hover preview", () => {
  beforeEach(() => { context.pageCache = createPageCache(); });

  it("uses lightweight clipboard thumbnails with explicit dimensions, truncates huge text, and copies on row click", async () => {
    const hugeText = `${"alpha ".repeat(200)}needle-at-end`;
    const entries: ClipboardHistoryEntry[] = [
      { id: "clip-img", createdAt: new Date(2026, 10, 21, 10, 0).getTime(), kind: "image", text: "", width: 2560, height: 1440, hash: "h1" },
      { id: "clip-long", createdAt: new Date(2026, 10, 20, 9, 0).getTime(), kind: "text", text: hugeText, width: 0, height: 0, hash: "h2" },
    ];
    const copied = vi.fn();
    setupTauriMock((command, args) => {
      if (command === "list_clipboard_history") return structuredClone(entries);
      if (command === "copy_clipboard_history") {
        copied(invokeArgs(args).id);
        return { entry: { ...entries[1], id: "clip-copy" }, limit: 500 };
      }
      return undefined;
    }, { shouldMockEvents: true });

    const { container } = render(<AppContext.Provider value={context}><ClipboardPage /></AppContext.Provider>);
    const img = await screen.findByRole("img", { name: "图片 2560 × 1440" });
    expect(img.getAttribute("src")).toContain("clipboard-thumb");
    expect(img.getAttribute("loading")).toBe("eager");
    expect(img.getAttribute("width")).toBe("114");
    expect(img.getAttribute("height")).toBe("64");
    expect(container.querySelector(".clip-copy-icon")).toBeNull();

    const textSpan = container.querySelector(".clip-text")!;
    expect(textSpan.textContent!.length).toBeLessThan(350);
    expect(textSpan.textContent).toContain("…");

    fireEvent.click(textSpan.closest("button")!);
    await waitFor(() => expect(copied).toHaveBeenCalledWith("clip-long"));

    // 输入数字日期可定位当天条目（包含图片条目）
    expect(screen.queryByRole("slider")).toBeNull();
    fireEvent.change(screen.getByRole("textbox", { name: "搜索剪贴板历史" }), { target: { value: "21" } });
    expect(screen.getByRole("img", { name: "图片 2560 × 1440" })).toBeTruthy();
    expect(container.querySelector(".clip-text")).toBeNull();
  });

  it("defers showing the recopied entry until returning to the page and keeps the original entry", async () => {
    const oldTime = new Date(2026, 10, 20, 9, 15).getTime();
    const newerTime = new Date(2026, 10, 21, 10, 0).getTime();
    const recopiedTime = new Date(2026, 10, 21, 17, 55).getTime();
    let entries: ClipboardHistoryEntry[] = [
      { id: "clip-new", createdAt: newerTime, kind: "text", text: "latest item", width: 0, height: 0, hash: "h-new" },
      { id: "clip-old", createdAt: oldTime, kind: "text", text: "older item", width: 0, height: 0, hash: "h-old" },
    ];
    setupTauriMock((command, args) => {
      if (command === "list_clipboard_history") return structuredClone(entries);
      if (command === "copy_clipboard_history") {
        const source = entries.find((item) => item.id === invokeArgs(args).id)!;
        const created: ClipboardHistoryEntry = {
          ...source,
          id: "clip-recopied",
          createdAt: recopiedTime,
        };
        entries = [created, ...entries];
        return { entry: structuredClone(created), limit: 500 };
      }
      if (command === "delete_clipboard_history") {
        const ids = invokeArgs(args).ids as string[];
        entries = entries.filter((item) => !ids.includes(item.id));
        return;
      }
      return undefined;
    }, { shouldMockEvents: true });

    const firstMount = render(<AppContext.Provider value={context}><ClipboardPage /></AppContext.Provider>);
    const olderText = await screen.findByText("older item");
    expect(screen.getAllByText("older item")).toHaveLength(1);

    fireEvent.click(olderText.closest("button")!);
    await waitFor(() => expect(entries).toHaveLength(3));
    // 当前留在剪贴板页时不立即插入新条目
    expect(screen.getAllByText("older item")).toHaveLength(1);

    // 即使在当前页删除了另一条触发列表回写，刚才放回剪贴板的新条目仍保持延迟
    const latestRow = screen.getByText("latest item").closest<HTMLElement>(".clip-entry")!;
    expect(within(latestRow).queryByRole("button", { name: "删除这条记录" })).toBeNull();
    fireEvent.keyDown(latestRow, { key: "ArrowLeft" });
    fireEvent.click(within(latestRow).getByRole("button", { name: "删除这条记录" }));
    await waitFor(() => expect(screen.queryByText("latest item")).toBeNull());
    expect(screen.getAllByText("older item")).toHaveLength(1);

    // 离开再回到剪贴板页后，新旧两条同时存在且各自保留原始/新时间
    firstMount.unmount();
    render(<AppContext.Provider value={context}><ClipboardPage /></AppContext.Provider>);
    const both = await screen.findAllByText("older item");
    expect(both).toHaveLength(2);
    expect(screen.getByText("17:55")).toBeTruthy();
    expect(screen.getByText("09:15")).toBeTruthy();
  });

  it("keeps a new copy received while a deletion is in flight", async () => {
    const old = { id: "old", createdAt: 1, kind: "text" as const, text: "delete me", width: 0, height: 0, hash: "old" };
    let finish!: () => void;
    setupTauriMock((command) => {
      if (command === "list_clipboard_history") return [old];
      if (command === "delete_clipboard_history") return new Promise<void>((resolve) => { finish = resolve; });
    });
    render(<AppContext.Provider value={context}><ClipboardPage /></AppContext.Provider>);
    const oldText = await screen.findByText("delete me");
    fireEvent.keyDown(oldText.closest<HTMLElement>(".clip-entry")!, { key: "ArrowLeft" });
    fireEvent.click(screen.getByRole("button", { name: "删除这条记录" }));
    await act(async () => {
      context.pageCache.clipboardChanged({ entry: { ...old, id: "new", text: "just copied", createdAt: 2 }, limit: 500 });
      finish();
    });
    expect(screen.queryByText("delete me")).toBeNull();
    expect(screen.getByText("just copied")).toBeTruthy();
  });

  it("offers a retry after a failed read instead of displaying an empty clipboard", async () => {
    const load = vi.fn().mockRejectedValueOnce("read failed").mockResolvedValueOnce([]);
    setupTauriMock((command) => command === "list_clipboard_history" ? load() : undefined);
    render(<AppContext.Provider value={context}><ClipboardPage /></AppContext.Provider>);
    expect(await screen.findByRole("heading", { name: "无法读取剪贴板历史" })).toBeTruthy();
    expect(screen.queryByRole("switch")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(await screen.findByRole("heading", { name: "还没有剪贴板记录" })).toBeTruthy();
    expect(load).toHaveBeenCalledTimes(2);
  });

  it("shows hover tooltips/previews only on text or image content, never on blank row space", async () => {
    const prevSurface = document.documentElement.dataset.surface;
    document.documentElement.dataset.surface = "app";
    try {
      const entries: ClipboardHistoryEntry[] = [
        { id: "clip-img", createdAt: new Date(2026, 10, 21, 14, 20).getTime(), kind: "image", text: "", width: 1600, height: 1000, hash: "h-img" },
        { id: "clip-txt", createdAt: new Date(2026, 10, 21, 14, 10).getTime(), kind: "text", text: "plain text", width: 0, height: 0, hash: "h-txt" },
      ];
      setupTauriMock((command) => {
        if (command === "list_clipboard_history") return structuredClone(entries);
        return undefined;
      }, { shouldMockEvents: true });

      const { container } = render(<AppContext.Provider value={context}><ClipboardPage /></AppContext.Provider>);
      const img = await screen.findByRole("img", { name: "图片 1600 × 1000" });
      const imgButton = img.closest("button")!;
      const txtSpan = screen.getByText("plain text");
      const txtButton = txtSpan.closest("button")!;
      for (const row of container.querySelectorAll(".clip-entry")) {
        expect(getComputedStyle(row).animation).not.toContain("rise-in");
      }

      // 整行按钮不挂 title，文字节点宽度收敛到文字自身而非撑满整行空白区
      expect(imgButton.getAttribute("title")).toBeNull();
      expect(txtButton.getAttribute("title")).toBeNull();
      expect(txtSpan.getAttribute("title")).toBe("plain text");
      expect(getComputedStyle(txtSpan).justifySelf).toBe("start");

      // 悬停文字行或图片行的空白区域不弹出悬浮预览
      fireEvent.pointerEnter(txtButton);
      expect(screen.queryByRole("tooltip")).toBeNull();
      fireEvent.pointerEnter(imgButton, { clientX: 600 });
      expect(screen.queryByRole("tooltip")).toBeNull();

      // 悬停到图片缩略图本身才弹出无损预览，移出缩略图到空白区立即收起
      fireEvent.pointerEnter(img, { clientX: 200 });
      const tip = screen.getByRole("tooltip");
      expect(tip.textContent).toBe("");
      expect(tip.querySelector(".hover-preview-foot")).toBeNull();
      const full = tip.querySelector<HTMLImageElement>("img.hover-preview-full");
      expect(full?.src).toContain("clipboard");
      expect(full?.src).not.toContain("clipboard-thumb");
      fireEvent.load(full!);
      expect(tip.textContent).toBe("");
      expect(tip.querySelector("time, .hover-preview-foot, .hover-preview-app-icon")).toBeNull();
      expect(imgButton.querySelector("time")).toBeTruthy();

      fireEvent.pointerLeave(img);
      expect(screen.queryByRole("tooltip")).toBeNull();

      // 再次移入缩略图后滚轮滚动也立即收起预览
      fireEvent.pointerEnter(img, { clientX: 200 });
      expect(screen.getByRole("tooltip")).toBeTruthy();
      fireEvent.scroll(container.querySelector(".clipboard-scroll")!);
      expect(screen.queryByRole("tooltip")).toBeNull();
    } finally {
      if (prevSurface === undefined) delete document.documentElement.dataset.surface;
      else document.documentElement.dataset.surface = prevSurface;
    }
  });

  it("virtualizes large clipboard lists with exact row heights and resets scroll on search", async () => {
    const baseTime = new Date(2026, 10, 21, 15, 0).getTime();
    const many: ClipboardHistoryEntry[] = Array.from({ length: 180 }, (_, i) => ({
      id: `clip-${i}`,
      createdAt: baseTime - i * 15 * 60_000,
      kind: i % 10 === 0 ? "image" : "text",
      text: i === 151 ? "deep-needle-text" : `clipboard item ${i}`,
      width: i % 10 === 0 ? 1200 : 0,
      height: i % 10 === 0 ? 600 : 0,
      hash: `h-${i}`,
    }));
    const heightSpy = vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(600);
    try {
      setupTauriMock((command) => {
        if (command === "list_clipboard_history") return structuredClone(many);
        return undefined;
      }, { shouldMockEvents: true });

      const { container } = render(<AppContext.Provider value={context}><ClipboardPage /></AppContext.Provider>);
      await waitFor(() => expect(container.querySelectorAll(".clip-entry").length).toBeGreaterThan(0));

      const mounted = container.querySelectorAll<HTMLElement>(".clip-entry");
      expect(mounted.length).toBeLessThan(180);
      const images = container.querySelectorAll(".clip-thumb");
      expect(images[0].getAttribute("loading")).toBe("eager");
      expect(images[images.length - 1].getAttribute("loading")).toBe("lazy");
      // 每一行虚拟化条目都带有显式像素高度，防止行高溢出重叠下一日期分组
      for (const row of mounted) {
        expect(row.style.height).toMatch(/^\d+px$/);
        expect(row.style.getPropertyValue("--i")).toBe("");
      }

      // 滚在深处时搜索并清除筛选，立即显示匹配项且无空白
      const scrollEl = container.querySelector<HTMLElement>(".clipboard-scroll")!;
      scrollEl.scrollTop = 3600;
      fireEvent.scroll(scrollEl);
      fireEvent.change(screen.getByRole("textbox", { name: "搜索剪贴板历史" }), { target: { value: "deep-needle-text" } });
      expect(await screen.findByText("deep-needle-text")).toBeTruthy();
      expect(scrollEl.scrollTop).toBe(0);
    } finally {
      heightSpy.mockRestore();
    }
  });

  it("reveals single-row delete on left swipe, horizontal wheel, or ArrowLeft without triggering copy", async () => {
    let entries: ClipboardHistoryEntry[] = [
      { id: "clip-a", createdAt: new Date(2026, 10, 21, 16, 0).getTime(), kind: "text", text: "first command", width: 0, height: 0, hash: "ha" },
      { id: "clip-b", createdAt: new Date(2026, 10, 21, 15, 30).getTime(), kind: "text", text: "second command", width: 0, height: 0, hash: "hb" },
    ];
    const copied = vi.fn();
    const deleted = vi.fn();
    setupTauriMock((command, args) => {
      if (command === "list_clipboard_history") return structuredClone(entries);
      if (command === "copy_clipboard_history") {
        copied(invokeArgs(args).id);
        return { entry: { ...entries[0], id: "clip-copy" }, limit: 500 };
      }
      if (command === "delete_clipboard_history") {
        const ids = invokeArgs(args).ids as string[];
        deleted(ids);
        entries = entries.filter((item) => !ids.includes(item.id));
      }
      return undefined;
    }, { shouldMockEvents: true });

    render(<AppContext.Provider value={context}><ClipboardPage /></AppContext.Provider>);
    const firstText = await screen.findByText("first command");
    const firstRow = firstText.closest<HTMLElement>(".clip-entry")!;
    const secondRow = screen.getByText("second command").closest<HTMLElement>(".clip-entry")!;

    // 默认隐藏删除按钮
    expect(screen.queryByRole("button", { name: "删除这条记录" })).toBeNull();

    const at = (x: number, y: number) => ({ pointerId: 1, isPrimary: true, pointerType: "touch", button: 0, clientX: x, clientY: y });
    function swipeRow(targetText: HTMLElement, row: HTMLElement, dx: number) {
      const firstMove = at(140 + Math.sign(dx) * 15, 80);
      fireEvent.pointerDown(targetText, at(140, 80));
      fireEvent.pointerMove(targetText, firstMove);
      // 触屏先隐式捕获子元素，整行接管后子元素触发 lostpointercapture 不应中断左滑
      fireEvent.lostPointerCapture(targetText, firstMove);
      fireEvent.pointerMove(row, at(140 + dx, 82));
      fireEvent.pointerUp(row, at(140 + dx, 82));
    }

    // 右滑关闭态或纵向滑动不展开删除按钮
    swipeRow(firstText, firstRow, 60);
    expect(within(firstRow).queryByRole("button", { name: "删除这条记录" })).toBeNull();
    fireEvent.pointerDown(firstRow, at(140, 80));
    fireEvent.pointerMove(firstRow, at(145, 140));
    fireEvent.pointerUp(firstRow, at(145, 140));
    expect(within(firstRow).queryByRole("button", { name: "删除这条记录" })).toBeNull();

    // 左滑呼出当前行删除按钮，且不会误触放回剪贴板
    swipeRow(firstText, firstRow, -64);
    expect(within(firstRow).getByRole("button", { name: "删除这条记录" })).toBeTruthy();
    expect(within(secondRow).queryByRole("button", { name: "删除这条记录" })).toBeNull();
    expect(copied).not.toHaveBeenCalled();

    // 右滑收回删除按钮
    swipeRow(firstText, firstRow, 64);
    expect(within(firstRow).queryByRole("button", { name: "删除这条记录" })).toBeNull();

    // 触控板横向滚轮左滑呼出、右滑收起
    fireEvent.wheel(secondRow, { deltaX: 24 });
    fireEvent.wheel(secondRow, { deltaX: 24 });
    expect(within(secondRow).getByRole("button", { name: "删除这条记录" })).toBeTruthy();
    fireEvent.wheel(secondRow, { deltaX: -50 });
    expect(within(secondRow).queryByRole("button", { name: "删除这条记录" })).toBeNull();

    // 键盘左方向键展开，右方向键 / Escape 收起并把焦点留回行主按钮
    const firstMain = firstRow.querySelector<HTMLButtonElement>(".clip-main")!;
    act(() => firstMain.focus());
    fireEvent.keyDown(firstMain, { key: "ArrowLeft" });
    expect(within(firstRow).getByRole("button", { name: "删除这条记录" })).toBeTruthy();
    fireEvent.keyDown(firstMain, { key: "Escape" });
    expect(within(firstRow).queryByRole("button", { name: "删除这条记录" })).toBeNull();
    expect(document.activeElement).toBe(firstMain);

    // 再次左滑呼出并点击删除
    swipeRow(firstText, firstRow, -64);
    fireEvent.click(within(firstRow).getByRole("button", { name: "删除这条记录" }));
    await waitFor(() => expect(deleted).toHaveBeenCalledWith(["clip-a"]));
    expect(screen.queryByText("first command")).toBeNull();
  });

  it("disables row action buttons and sidebar Clear History while an async clipboard mutation is pending so duplicate clicks cannot race", async () => {
    let entries: ClipboardHistoryEntry[] = [
      { id: "clip-1", createdAt: new Date(2026, 10, 21, 16, 10).getTime(), kind: "text", text: "alpha entry", width: 0, height: 0, hash: "h1" },
      { id: "clip-2", createdAt: new Date(2026, 10, 21, 16, 0).getTime(), kind: "text", text: "beta entry", width: 0, height: 0, hash: "h2" },
      { id: "clip-3", createdAt: new Date(2026, 10, 21, 15, 50).getTime(), kind: "text", text: "gamma entry", width: 0, height: 0, hash: "h3" },
    ];
    let resolveDelete!: () => void;
    const deleteCalls: string[][] = [];
    setupTauriMock((command, args) => {
      if (command === "list_clipboard_history") return structuredClone(entries);
      if (command === "delete_clipboard_history") {
        const ids = invokeArgs(args).ids as string[];
        deleteCalls.push(ids);
        return new Promise<void>((resolve) => {
          resolveDelete = () => {
            entries = entries.filter((item) => !ids.includes(item.id));
            resolve();
          };
        });
      }
      return undefined;
    }, { shouldMockEvents: true });

    const navContext: AppContextValue = {
      ...context,
      caps: {
        os: "macos",
        displayServer: "n/a",
        recording: { available: true },
        recordingSystemAudio: { available: true },
        recordingMicrophone: { available: true },
        autostart: { available: true },
        includeCursor: { available: true },
        clipboardHistory: { available: true },
      },
    };
    const { container } = render(
      <AppContext.Provider value={navContext}>
        <SideNav />
        <ClipboardPage />
      </AppContext.Provider>,
    );
    const firstRow = (await screen.findByText("alpha entry")).closest<HTMLElement>(".clip-entry")!;
    expect(within(container.querySelector(".mw-toolbar")!).queryByRole("button", { name: "清空剪贴板历史" })).toBeNull();
    fireEvent.keyDown(firstRow, { key: "ArrowLeft" });
    const rowDeleteButton = within(firstRow).getByRole<HTMLButtonElement>("button", { name: "删除这条记录" });
    const clipNavButton = screen.getByRole<HTMLButtonElement>("button", { name: "剪贴板" });
    expect(rowDeleteButton.disabled).toBe(false);

    // 1. 行级异步删除未决期间：同步重复点击和重渲染后点击均不会发起并发 IPC，所有行操作按钮与侧栏右键清空项皆为 disabled
    fireEvent.click(rowDeleteButton);
    fireEvent.click(rowDeleteButton);
    expect(deleteCalls).toEqual([["clip-1"]]);

    const rowActionButtonsWhileRowPending = [...container.querySelectorAll<HTMLButtonElement>(".clip-row-actions button")];
    expect(rowActionButtonsWhileRowPending.length).toBe(3);
    for (const btn of rowActionButtonsWhileRowPending) {
      expect(btn.disabled).toBe(true);
      fireEvent.click(btn);
    }
    fireEvent.contextMenu(clipNavButton);
    const busyMenuItem = screen.getByRole<HTMLButtonElement>("menuitem", { name: "清空剪贴板历史" });
    expect(busyMenuItem.disabled).toBe(true);
    fireEvent.click(busyMenuItem);
    expect(screen.queryByRole("alertdialog")).toBeNull();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(deleteCalls).toEqual([["clip-1"]]);

    await act(async () => {
      resolveDelete();
    });
    expect(screen.queryByText("alpha entry")).toBeNull();
    for (const btn of container.querySelectorAll<HTMLButtonElement>(".clip-row-actions button")) {
      expect(btn.disabled).toBe(false);
    }

    // 2. 侧栏右键清空剪贴板历史异步删除未决期间：确认弹窗按钮与所有行操作按钮皆为 disabled，重复点击不会竞态
    fireEvent.contextMenu(clipNavButton);
    const clearMenuItem = screen.getByRole<HTMLButtonElement>("menuitem", { name: "清空剪贴板历史" });
    expect(clearMenuItem.disabled).toBe(false);
    fireEvent.click(clearMenuItem);
    const dialog = screen.getByRole("alertdialog");
    const confirmButton = within(dialog).getByRole<HTMLButtonElement>("button", { name: "清空" });
    fireEvent.click(confirmButton);
    fireEvent.click(confirmButton);
    expect(deleteCalls).toEqual([["clip-1"], ["clip-2", "clip-3"]]);

    expect(within(dialog).getByRole<HTMLButtonElement>("button", { name: "取消" }).disabled).toBe(true);
    expect(within(dialog).getByRole<HTMLButtonElement>("button", { name: "正在删除…" }).disabled).toBe(true);
    for (const btn of container.querySelectorAll<HTMLButtonElement>(".clip-row-actions button")) {
      expect(btn.disabled).toBe(true);
      fireEvent.click(btn);
    }
    expect(deleteCalls).toEqual([["clip-1"], ["clip-2", "clip-3"]]);

    await act(async () => {
      resolveDelete();
    });
    expect(await screen.findByRole("heading", { name: "还没有剪贴板记录" })).toBeTruthy();

    // 3. 清空后再次右键「剪贴板」，菜单仍弹出但「清空剪贴板历史」置灰禁用
    fireEvent.contextMenu(clipNavButton);
    expect(screen.getByRole<HTMLButtonElement>("menuitem", { name: "清空剪贴板历史" }).disabled).toBe(true);
  });
});

describe("clipboard privacy", () => {
  function setup(save: (prefs: unknown) => unknown, onSaved = vi.fn()) {
    const clipboardPrivacy = {
      paused: false, credentials: true, codes: true, identifiers: true, contacts: false, excludedApps: [],
    };
    const app = { id: "app.vault", name: "Vault" };
    const ctx = { ...context, settings: { ...settings, clipboardPrivacy }, onSaved, pageCache: createPageCache() };
    setupTauriMock((command, args) => {
      if (command === "list_clipboard_apps") return [app];
      if (command === "list_clipboard_history") return [];
      if (command === "save_preferences") return save(invokeArgs(args).prefs);
      return undefined;
    }, { shouldMockEvents: true });
    render(<AppContext.Provider value={ctx}><ClipboardPage /></AppContext.Provider>);
    fireEvent.click(screen.getByRole("button", { name: "剪贴板隐私" }));
    return { app, clipboardPrivacy, onSaved };
  }

  it("saves only the privacy patch and allows removing a running app before committing", async () => {
    const save = vi.fn().mockResolvedValue(settings);
    const { app, clipboardPrivacy, onSaved } = setup(save);
    const select = screen.getByRole("combobox");
    await screen.findByRole("option", { name: app.name });
    fireEvent.change(select, { target: { value: app.id } });
    fireEvent.click(screen.getByRole("button", { name: "移除「Vault」" }));
    fireEvent.change(select, { target: { value: app.id } });
    fireEvent.click(screen.getByRole("switch", { name: "暂停自动记录" }));
    fireEvent.click(screen.getByRole("switch", { name: "中国大陆手机号和邮箱" }));
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    await waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
    expect(save).toHaveBeenCalledWith({ clipboardPrivacy: { ...clipboardPrivacy, paused: true, contacts: true, excludedApps: [app] } });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("does not apply failed changes and lets users discard the draft", async () => {
    const { onSaved } = setup(vi.fn().mockRejectedValue("disk full"));
    fireEvent.click(screen.getByRole("switch", { name: "带提示词的验证码" }));
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    await screen.findByText("disk full");
    expect(onSaved).not.toHaveBeenCalled();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    fireEvent.click(screen.getByRole("button", { name: "剪贴板隐私" }));
    expect(screen.getByRole("switch", { name: "带提示词的验证码" }).getAttribute("aria-checked")).toBe("true");
  });
});
