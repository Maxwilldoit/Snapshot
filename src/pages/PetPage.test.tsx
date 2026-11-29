import { StrictMode } from "react";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { invokeArgs, setupTauriMock, type IPCHandler } from "../test/tauri";
import type { Settings } from "../types";

vi.mock("../lib/petAutoScale", () => ({ measurePetScale: vi.fn().mockResolvedValue(null) }));

const base: Settings = {
  baseUrl: "", model: "", hasApiKey: false, templates: [], activeTemplateId: "builtin-default",
  selectedAppearanceId: "app-icon", petAssets: [], petScale: 100, shortcuts: [],
  snapshotFormat: "png", saveDir: "", recordingDir: "",
  shutterSound: "crisp", customSoundPath: null,
  launchOnBoot: false, includeCursor: false, recordSystemAudio: false,
  recordMicrophone: false,
};

async function renderPetPage(handle: IPCHandler = () => undefined, settings: Settings = base) {
  const ipc = vi.fn<IPCHandler>((command, payload) => command === "load_settings" ? structuredClone(settings) : handle(command, payload));
  setupTauriMock(ipc, { currentWindow: "main", shouldMockEvents: true });
  vi.resetModules();
  const { App } = await import("../App");
  const view = render(<StrictMode><App /></StrictMode>);
  const user = userEvent.setup();
  // 侧栏「桌面伴侣」下每只一行；先点名字打开桌面上那只的详情
  await screen.findByRole("group", { name: "桌面伴侣" });
  await user.click(petMainButton(settings.selectedAppearanceId));
  return { user, unmount: view.unmount, calls: (command: string) => ipc.mock.calls.filter(([name]) => name === command) };
}

const shelfSettings: Settings = {
  ...base,
  selectedAppearanceId: "old",
  petAssets: [
    { id: "legacy-z", name: "旧素材 Z", path: "pets/legacy-z.gif", entry: "idle.gif", animations: ["idle.gif"], lastUsedAt: 10_000 },
    { id: "twin-z", name: "同名伙伴", path: "pets/twin-z.gif", entry: "idle.gif", animations: ["idle.gif"], importedAt: 200, lastUsedAt: 300 },
    { id: "old", name: "最早导入", path: "pets/old.gif", entry: "idle.gif", animations: ["idle.gif"], importedAt: 100, lastUsedAt: 9_000 },
    { id: "new", name: "最新导入", path: "pets/new.gif", entry: "idle.gif", animations: ["idle.gif"], importedAt: 300, lastUsedAt: 100 },
    { id: "twin-a", name: "同名伙伴", path: "pets/twin-a.gif", entry: "idle.gif", animations: ["idle.gif"], importedAt: 200, lastUsedAt: 8_000 },
    { id: "legacy-a", name: "旧素材 A", path: "pets/legacy-a.gif", entry: "idle.gif", animations: ["idle.gif"], importedAt: 0, lastUsedAt: 20_000 },
  ],
};

/** 应用图标固定在最前；其余后导入的在前，导入时间相同保留原顺序 */
const shelfOrder = ["app-icon", "new", "twin-z", "twin-a", "old", "legacy-z", "legacy-a"];

function petGroup() {
  return screen.getByRole("group", { name: "桌面伴侣" });
}

function sidebarIds() {
  return Array.from(petGroup().querySelectorAll<HTMLElement>("[data-pet-id]")).map((row) => row.dataset.petId);
}

function petRow(id: string) {
  const row = petGroup().querySelector<HTMLElement>(`[data-pet-id="${id}"]`);
  if (!row) throw new Error(`侧栏里找不到 ${id}`);
  return row;
}

/** 单击名称浏览详情，双击或键盘激活切换桌面伴侣。 */
function petMainButton(id: string) {
  const button = petRow(id).querySelector<HTMLElement>(".nav-pet-main");
  if (!button) throw new Error(`${id} 行里找不到详情按钮`);
  return button;
}

/** 名称按钮的按下状态反映当前桌面伴侣。 */
function deskIds() {
  return sidebarIds().filter((id) => petMainButton(id!).getAttribute("aria-pressed") === "true");
}

describe("侧栏里伴侣的固定位置", () => {
  it("导航文字同列，伴侣行只有名称，没有圆圈开关", async () => {
    await renderPetPage();

    const nav = screen.getByRole("navigation", { name: "主导航" });
    const groups = Array.from(nav.querySelectorAll<HTMLElement>(".nav-group"));
    for (const group of groups.slice(0, 2)) {
      expect(group.querySelector(".nav-item > svg")).toBeNull();
    }

    const row = petGroup().querySelector<HTMLElement>('[data-pet-id="app-icon"]')!;
    const main = row.querySelector<HTMLElement>(".nav-pet-main")!;
    expect(row.firstElementChild).toBe(main);
    expect(row.lastElementChild).toBe(main);
    expect(row.querySelector(".pet-dot")).toBeNull();
    expect(main.firstElementChild?.classList.contains("nav-label")).toBe(true);
    expect(main.querySelector(".nav-avatar")).toBeNull();
    expect(main.textContent).toBe("应用图标");
  });

  it("按导入时间由新到旧排列，相同或缺省时间沿用原顺序，不受选中项和最近使用时间影响", async () => {
    await renderPetPage(undefined, shelfSettings);

    expect(sidebarIds()).toEqual(shelfOrder);
    expect(deskIds()).toEqual(["old"]);
    expect(petMainButton("old").getAttribute("aria-current")).toBe("page");
    expect(within(petGroup()).getAllByRole("button", { name: /^同名伙伴/ })).toHaveLength(2);
    expect(petMainButton("old").getAttribute("aria-description")).toContain("双击");
    expect(petMainButton("old").getAttribute("aria-pressed")).toBe("true");
    expect(petMainButton("new").getAttribute("aria-pressed")).toBe("false");
  });

  it("素材丢失时能查看详情，但双击和键盘均不能切换", async () => {
    const settings: Settings = {
      ...base,
      petAssets: [{ id: "gone", name: "丢了的", path: "pets/gone.gif", entry: "idle.gif", animations: ["idle.gif"], missing: true }],
    };
    const { user, calls } = await renderPetPage(undefined, settings);
    await user.click(petMainButton("gone"));
    await waitFor(() => expect(petMainButton("gone").getAttribute("aria-current")).toBe("page"));
    await user.dblClick(petMainButton("gone"));
    await user.keyboard("{Enter}");
    expect(calls("select_pet_appearance")).toHaveLength(0);
  });

  it("单击只看详情，双击切换，更多菜单隐藏，设置返回或广播后位置不变", async () => {
    let saved = structuredClone(shelfSettings);
    let lastUsedAt = 30_000;
    const handle: IPCHandler = (command, payload) => {
      if (command === "hide_pet") {
        saved = { ...saved, petHidden: true };
        return structuredClone(saved);
      }
      if (command !== "select_pet_appearance") return undefined;
      const id = String(invokeArgs(payload).id);
      saved = {
        ...saved,
        selectedAppearanceId: id,
        petHidden: false,
        petAssets: saved.petAssets.map((asset) => asset.id === id ? { ...asset, lastUsedAt: ++lastUsedAt } : asset),
      };
      return structuredClone(saved);
    };
    const { user, calls, unmount } = await renderPetPage(handle, saved);
    const backendOrder = saved.petAssets.map((asset) => asset.id);

    for (const id of ["twin-a", "twin-z", "old", "app-icon"]) {
      await user.click(petMainButton(id));
      // 只是看一看，桌面上那只还没换
      await waitFor(() => expect(petMainButton(id).getAttribute("aria-current")).toBe("page"));
      if (id !== saved.selectedAppearanceId) {
        expect(calls("select_pet_appearance").filter(([, payload]) => invokeArgs(payload).id === id)).toHaveLength(0);
        await user.dblClick(petMainButton(id));
      }
      await waitFor(() => expect(deskIds()).toEqual([id]));

      expect(saved.selectedAppearanceId).toBe(id);
      if (id !== "app-icon") expect(saved.petAssets.find((asset) => asset.id === id)?.lastUsedAt).toBe(lastUsedAt);
      expect(sidebarIds()).toEqual(shelfOrder);
      expect(saved.petAssets.map((asset) => asset.id)).toEqual(backendOrder);
    }
    expect(calls("select_pet_appearance").map(([, payload]) => invokeArgs(payload).id)).toEqual(["twin-a", "twin-z", "old", "app-icon"]);

    await user.dblClick(petMainButton("app-icon"));
    expect(calls("select_pet_appearance")).toHaveLength(4);
    expect(calls("hide_pet")).toHaveLength(0);
    await user.click(screen.getByRole("button", { name: "更多" }));
    await user.click(screen.getByRole("menuitem", { name: "隐藏桌面伴侣" }));
    await waitFor(() => expect(deskIds()).toEqual([]));
    expect(calls("hide_pet")).toHaveLength(1);
    expect(saved.petHidden).toBe(true);
    expect(saved.selectedAppearanceId).toBe("app-icon");
    await user.dblClick(petMainButton("app-icon"));
    await waitFor(() => expect(deskIds()).toEqual(["app-icon"]));
    expect(saved.petHidden).toBe(false);

    // 独立窗口的设置广播也会带来新的数组和最近使用时间。
    saved = {
      ...saved,
      selectedAppearanceId: "twin-a",
      petAssets: saved.petAssets.map((asset) => ({ ...asset, lastUsedAt: ++lastUsedAt })),
    };
    const { emit } = await import("@tauri-apps/api/event");
    await act(async () => emit("settings-changed", structuredClone(saved)));
    expect(deskIds()).toEqual(["twin-a"]);
    expect(sidebarIds()).toEqual(shelfOrder);

    unmount();
    await renderPetPage(handle, saved);
    expect(deskIds()).toEqual(["twin-a"]);
    expect(sidebarIds()).toEqual(shelfOrder);
  });
});

async function openCatalogItem(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole("button", { name: "更多" }));
  await user.click(await screen.findByRole("menuitem", { name: "浏览素材库…" }));
}

describe("伴侣双击与键盘切换", () => {
  it("Enter 和空格可切换伴侣，单击只浏览", async () => {
    let saved = structuredClone(shelfSettings);
    const { user, calls } = await renderPetPage((command, payload) => {
      if (command !== "select_pet_appearance") return undefined;
      saved = { ...saved, selectedAppearanceId: String(invokeArgs(payload).id), petHidden: false };
      return structuredClone(saved);
    }, saved);
    await user.click(petMainButton("new"));
    expect(calls("select_pet_appearance")).toHaveLength(0);
    await user.keyboard("{Enter}");
    await waitFor(() => expect(deskIds()).toEqual(["new"]));
    await user.click(petMainButton("twin-a"));
    await user.keyboard(" ");
    await waitFor(() => expect(deskIds()).toEqual(["twin-a"]));
    expect(calls("select_pet_appearance")).toHaveLength(2);
  });

  it("切换未完成时阻止重复提交，失败可重试", async () => {
    let rejectSwitch: (reason: string) => void = () => {};
    let attempt = 0;
    const { user, calls } = await renderPetPage((command) => {
      if (command !== "select_pet_appearance") return undefined;
      if (++attempt === 1) return new Promise((_resolve, reject) => { rejectSwitch = reject; });
      return { ...shelfSettings, selectedAppearanceId: "new" };
    }, shelfSettings);
    await user.dblClick(petMainButton("new"));
    await user.dblClick(petMainButton("new"));
    expect(calls("select_pet_appearance")).toHaveLength(1);
    await act(async () => rejectSwitch("切换失败"));
    expect((await screen.findAllByText("切换失败")).length).toBeGreaterThan(0);
    expect(deskIds()).toEqual(["old"]);
    await user.dblClick(petMainButton("new"));
    await waitFor(() => expect(deskIds()).toEqual(["new"]));
    expect(calls("select_pet_appearance")).toHaveLength(2);
  });
});

describe("桌面伴侣素材库入口", () => {
  it("只打开独立窗口，主页面不加载目录或展开素材卡片", async () => {
    const { user, calls } = await renderPetPage();
    expect(calls("fetch_pet_catalog")).toHaveLength(0);
    await openCatalogItem(user);
    await openCatalogItem(user);
    expect(calls("show_pet_catalog")).toHaveLength(2);
    expect(calls("fetch_pet_catalog")).toHaveLength(0);
    expect(screen.queryByRole("region", { name: "素材库" })).toBeNull();
    expect(screen.queryByRole("textbox", { name: "筛选素材库" })).toBeNull();
  });

  it("打开失败时在主页面显示原因", async () => {
    const { user } = await renderPetPage((command) => command === "show_pet_catalog" ? Promise.reject("窗口创建失败") : undefined);
    await openCatalogItem(user);
    expect((await screen.findAllByText("打开素材库失败：窗口创建失败")).length).toBeGreaterThan(0);
  });

  it("收到素材库导入的设置广播后更新侧栏和当前伴侣", async () => {
    await renderPetPage();
    const { emit } = await import("@tauri-apps/api/event");
    await act(async () => emit("settings-changed", {
      ...base, selectedAppearanceId: "catalog-new",
      petAssets: [{ id: "catalog-new", name: "新伙伴", path: "pets/new.zip", entry: "idle.gif", animations: ["idle.gif"] }],
    }));
    expect(deskIds()).toEqual(["catalog-new"]);
    expect(screen.getByRole("heading", { name: "新伙伴" })).toBeTruthy();
  });
});

describe("桌面伴侣页面滚动", () => {
  it("桌宠与桌面设置共享左栏，动作单独占右栏，两栏互不包含", async () => {
    await renderPetPage(undefined, {
      ...base,
      selectedAppearanceId: "many",
      petAssets: [{
        id: "many",
        name: "多动作伴侣",
        path: "pets/many.zip",
        entry: "idle.gif",
        animations: ["idle.gif", "walk.gif", "wave.gif"],
      }],
    });

    const main = screen.getByRole("region", { name: "当前伴侣" });
    const actions = screen.getByRole("region", { name: "动作" });

    expect(main.getAttribute("class")).toContain("pet-main-pane");
    expect(actions.getAttribute("class")).toContain("pet-actions-pane");
    expect(main.parentElement).toBe(actions.parentElement);
    expect(main).toHaveProperty("tabIndex", 0);
    expect(actions).toHaveProperty("tabIndex", -1);
    expect(within(main).getByRole("heading", { name: "桌面" })).toBeTruthy();
    expect(within(main).queryByRole("radiogroup", { name: "预览动作" })).toBeNull();
    expect(within(actions).getByRole("radiogroup", { name: "预览动作" })).toBeTruthy();
    expect(within(actions).queryByRole("heading", { name: "桌面" })).toBeNull();

    const heading = within(actions).getByRole("heading", { name: "动作" });
    const scroll = within(actions).getByRole("region", { name: "动作列表" });
    expect(scroll.getAttribute("class")).toContain("pet-actions-scroll");
    expect(scroll).toHaveProperty("tabIndex", 0);
    expect(scroll.contains(heading)).toBe(false);
    expect(heading.nextElementSibling).toBe(scroll);
    expect(within(scroll).getByRole("radiogroup", { name: "预览动作" })).toBeTruthy();
  });

  it("没有动作时只保留预览和桌面设置，不留下空白右栏", async () => {
    await renderPetPage();

    const main = screen.getByRole("region", { name: "当前伴侣" });
    const grid = main.parentElement;
    expect(grid?.getAttribute("class")).toContain("is-single");
    expect(within(main).getByRole("heading", { name: "桌面" })).toBeTruthy();
    expect(grid?.querySelector(".pet-actions-pane")).toBeNull();
  });

  it("大肥鱼动作列表自动展示内置的「碰撞回应-摔倒拍拍灰 / 摔倒摸摸头」并支持点击预览，新包自带时绝不重复", async () => {
    await renderPetPage(undefined, {
      ...base,
      selectedAppearanceId: "whale",
      petAssets: [{
        id: "whale",
        name: "大肥鱼",
        path: "pets/whale.zip",
        entry: "待机呼吸休闲.webm",
        animations: [
          "待机呼吸休闲.webm",
          "被鼠标拖拽悬空反馈.webm",
          "点击回应-开心跃动.webm",
          "点击回应-害羞惊讶.webm",
        ],
      }],
    });

    const group = screen.getByRole("radiogroup", { name: "预览动作" });
    const dustRadio = within(group).getByRole("radio", { name: "碰撞回应-摔倒拍拍灰" });
    const rubRadio = within(group).getByRole("radio", { name: "碰撞回应-摔倒摸摸头" });
    expect(dustRadio.getAttribute("aria-checked")).toBe("false");
    expect(rubRadio.getAttribute("aria-checked")).toBe("false");
    await act(async () => {
      dustRadio.click();
    });
    expect(dustRadio.getAttribute("aria-checked")).toBe("true");
  });

  it("玛奇玛动作列表自动补齐内置的「碰撞回应-轻拂西裤灰尘 / 理正领带微笑」并保持原有动作中文名", async () => {
    await renderPetPage(undefined, {
      ...base,
      selectedAppearanceId: "makima",
      petAssets: [{
        id: "makima",
        name: "玛奇玛 · 像素",
        path: "pets/makima.zip",
        source: "https://github.com/Maxwilldoit/Pets#makima-pixel",
        entry: "makima_pixel/gifs/makima_idle.gif",
        animations: [
          "makima_pixel/gifs/makima_idle.gif",
          "makima_pixel/gifs/makima_wave.gif",
        ],
      }],
    });

    const group = screen.getByRole("radiogroup", { name: "预览动作" });
    expect(within(group).getByRole("radio", { name: "待机" })).toBeTruthy();
    expect(within(group).getByRole("radio", { name: "招手" })).toBeTruthy();
    const dustRadio = within(group).getByRole("radio", { name: "碰撞回应-轻拂西裤灰尘" });
    const tieRadio = within(group).getByRole("radio", { name: "碰撞回应-理正领带微笑" });
    expect(dustRadio.getAttribute("aria-checked")).toBe("false");
    expect(tieRadio.getAttribute("aria-checked")).toBe("false");
  });
});

if (!Element.prototype.scrollTo) Element.prototype.scrollTo = () => {};
