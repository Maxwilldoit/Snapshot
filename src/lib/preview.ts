import { emit } from "@tauri-apps/api/event";
import { mockConvertFileSrc, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { InvokeArgs } from "@tauri-apps/api/core";
import type { PetAsset, PetCatalogAsset, PlatformCapabilities, PromptHistoryEntry, RecordingRecord, SavedPrompt, Settings, ShortcutAction, SnapshotRecord, TrashEntry } from "../types";
import defaultShortcuts from "../../src-tauri/src/default-shortcuts.json";
import { demoVideos } from "./demoVideos";
import { getActiveLanguage, translate } from "./i18n";

/**
 * 浏览器预览（直接 `npm run dev` 打开页面）用的假后端。
 *
 * 界面代码只认 invoke；这里在最底层把 invoke 接住，业务代码就不必每个函数都判断
 * 「是不是在 Tauri 里」。只在没有 Tauri 时由 main.tsx 动态加载，不进正式包的执行路径。
 *
 * 地址里带 `?demo` 时装一份演示数据（历史、活动、伴侣），方便看界面在「用了一阵子」之后的样子；
 * `?window=quick-menu` 可以单独看输入框。
 */

const params = new URLSearchParams(window.location.search);
const demo = params.has("demo");
const previewOs = params.get("os") ?? "windows";
const parsedDemoCount = Number.parseInt(params.get("demo") ?? "", 10);
const demoSnapshotCount =
  Number.isFinite(parsedDemoCount) && parsedDemoCount > 0 ? Math.max(1, parsedDemoCount - 3) : 186;
const windowLabel = params.get("window") ?? "main";
const petBounds = { x: 0, y: 0, width: 80, height: 80 };

const minutesAgo = (minutes: number) => Date.now() - minutes * 60_000;

const BUILTIN_PROMPT = "你是提示词改写专家。保持原意不变，将用户草稿整理为清晰、完整、可执行的指令。只输出改写后的提示词。";

const demoSnapshotSvgCache = new Map<string, string>();
const demoAppIconCache = new Map<string, string>();

/** 演示截图：按记录的真实比例画一张「窗口示意图」，浏览器预览里不依赖 media:// 协议。 */
function demoSnapshotImage(record: SnapshotRecord) {
  const palette = ["#dfe7f2", "#e8e2d4", "#dde8dd", "#e6dfe8", "#f0e3da", "#dce8ea"];
  const index = record.id.split("").reduce((sum, ch) => sum + ch.charCodeAt(0), 0);
  const bg = palette[index % palette.length];
  const w = Math.max(1, record.width);
  const h = Math.max(1, record.height);
  const label = record.appName.replace(/[<>&"]/g, "");
  const cacheKey = `${bg}:${w}x${h}:${label}`;
  const cached = demoSnapshotSvgCache.get(cacheKey);
  if (cached) return cached;
  const bar = Math.max(18, Math.round(h * 0.06));
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">`
    + `<rect width="${w}" height="${h}" fill="${bg}"/>`
    + `<rect width="${w}" height="${bar}" fill="rgba(0,0,0,0.14)"/>`
    + `<circle cx="${bar * 0.6}" cy="${bar / 2}" r="${bar * 0.18}" fill="rgba(255,255,255,0.75)"/>`
    + `<text x="${bar * 1.2}" y="${bar * 0.68}" font-family="sans-serif" font-size="${Math.round(bar * 0.5)}" fill="rgba(0,0,0,0.55)">${label}</text>`
    + `<rect x="${w * 0.06}" y="${bar + h * 0.06}" width="${w * 0.4}" height="${Math.max(8, h * 0.05)}" rx="4" fill="rgba(0,0,0,0.12)"/>`
    + `<rect x="${w * 0.06}" y="${bar + h * 0.16}" width="${w * 0.88}" height="${Math.max(6, h * 0.03)}" rx="3" fill="rgba(0,0,0,0.08)"/>`
    + `<rect x="${w * 0.06}" y="${bar + h * 0.23}" width="${w * 0.72}" height="${Math.max(6, h * 0.03)}" rx="3" fill="rgba(0,0,0,0.08)"/>`
    + `<rect x="${w * 0.06}" y="${bar + h * 0.3}" width="${w * 0.8}" height="${Math.max(6, h * 0.03)}" rx="3" fill="rgba(0,0,0,0.08)"/>`
    + `</svg>`;
  const uri = `data:image/svg+xml,${encodeURIComponent(svg)}`;
  demoSnapshotSvgCache.set(cacheKey, uri);
  return uri;
}

/** 演示来源应用稳定标识：用一个可执行文件路径冒充，仅供预览角标取图，不代表真实应用 */
function demoAppId(appName: string) {
  return `/usr/bin/${appName.toLowerCase().replace(/\s+/g, "-")}`;
}

/** 演示来源应用图标：按标识取色、取首字母画一个圆角方块，让 ?demo 下的角标可见且有区分 */
function demoAppIcon(id: string) {
  const cached = demoAppIconCache.get(id);
  if (cached) return cached;
  const palette = ["#4285f4", "#ea4335", "#34a853", "#fbbc05", "#9c27b0", "#00acc1", "#ff7043", "#7cb342"];
  const index = id.split("").reduce((sum, ch) => sum + ch.charCodeAt(0), 0);
  const color = palette[index % palette.length];
  const stem = id.split("/").pop() || "app";
  const letter = (stem.replace(/[^a-zA-Z一-龥]/g, "").charAt(0) || "A").toUpperCase();
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><rect width="64" height="64" rx="14" fill="${color}"/><text x="32" y="44" font-family="sans-serif" font-size="34" font-weight="bold" fill="#fff" text-anchor="middle">${letter}</text></svg>`;
  const uri = `data:image/svg+xml,${encodeURIComponent(svg)}`;
  demoAppIconCache.set(id, uri);
  return uri;
}

/** 演示桌宠：一只简单的猫，供侧栏头像和舞台使用 */
function demoPetImage(color: string) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="160" viewBox="0 0 160 160"><g stroke="#403d36" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="M42 62 46 26 70 48Q80 44 90 48L114 26 118 62Q134 84 118 112Q108 130 80 129Q52 130 42 112Q26 84 42 62Z" fill="${color}"/><path d="M62 82v6m36-6v6m-26 12q8 7 16 0" fill="none"/><path d="M56 124v10m48-10v10"/></g></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

const demoPetColors = ["#e8d8bc", "#c9d6cf", "#ded4b8", "#d9c9c2", "#cfd4e0", "#e0d3c4", "#d6e0ca", "#c9c3b7"];

/** 素材库的演示图内嵌在预览后端，不访问真实仓库，也不代表真实素材或授权。 */
function demoCatalogPreview(body: string, color: string) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="130" viewBox="0 0 160 130"><g stroke="#403d36" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="M48 119h64" stroke="#c9c3b7"/><g fill="${color}">${body}</g><path d="M68 71v5m24-5v5m-17 10q5 5 10 0" fill="none"/><path d="M60 113v5m40-5v5"/></g></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

const catalogFixtures: PetCatalogAsset[] = [
  {
    id: "demo-paper", name: "演示 · 纸团", description: "圆滚滚的纸面小伙伴。这是浏览器演示素材，供预览和试用导入流程。",
    tags: ["演示", "纸面", "安静"], version: "1.0.0-demo", file: "demo-paper.zip", sizeBytes: 1_572_864,
    previewUrl: demoCatalogPreview('<path d="M42 53 45 24 65 43Q80 37 95 43L115 24 118 53Q132 75 117 101Q108 116 80 115Q52 116 43 101Q28 75 42 53Z"/><path d="M47 56 57 60m52-4-10 4" fill="none"/>', "#e8d8bc"),
    sha256: "0".repeat(64), downloadUrl: "https://example.invalid/snapshot-demo/demo-paper.zip", licenseStatus: "演示数据 · 不代表素材授权",
  },
  {
    id: "demo-block", name: "演示 · 方块", description: "一位有棱有角的桌面伙伴。示例图与素材信息均为本地演示数据。",
    tags: ["演示", "几何"], version: "1.2.0-demo", file: "demo-block.zip", sizeBytes: 3_145_728,
    previewUrl: demoCatalogPreview('<rect x="41" y="43" width="78" height="70" rx="10"/><path d="M80 43V27m-8 0h16M41 80H30v15m89-15h11v15" fill="none"/>', "#b5c7c3"),
    sha256: "1".repeat(64), downloadUrl: "https://example.invalid/snapshot-demo/demo-block.zip", licenseStatus: "演示数据 · 不代表素材授权",
  },
  {
    id: "demo-sprout", name: "演示 · 绿芽", description: "顶着一片新叶的小伙伴。可以试着导入，再回到素材库重新导入。",
    tags: ["演示", "植物", "轻巧"], version: "1.0.0-demo", file: "demo-sprout.zip", sizeBytes: 786_432,
    previewUrl: demoCatalogPreview('<path d="M80 48Q42 45 40 81Q37 114 80 114Q123 114 120 81Q118 45 80 48Z"/><path d="M80 48Q79 18 106 19Q107 44 80 48Z" fill="#a8b895"/><path d="M80 46 94 32" fill="none"/>', "#ded4b8"),
    sha256: "2".repeat(64), downloadUrl: "https://example.invalid/snapshot-demo/demo-sprout.zip", licenseStatus: "演示数据 · 不代表素材授权",
  },
];

const demoShortcuts: Partial<Record<ShortcutAction, string>> = {
  snapshot: "CommandOrControl+Shift+A",
  record: "CommandOrControl+Alt+R",
  prompts: "CommandOrControl+Shift+P",
  palette: "Alt+Space",
};

let settings: Settings = {
  baseUrl: demo ? "https://api.deepseek.com/v1" : "",
  model: demo ? "deepseek-chat" : "",
  hasApiKey: demo,
  templates: [
    {
      id: "builtin-default",
      name: "清晰、可执行",
      builtin: true,
      content: BUILTIN_PROMPT,
    },
    ...(demo
      ? [
          { id: "custom-code", name: "代码修改任务", builtin: false, content: "把草稿改写成给编程助手的修改任务……" },
          { id: "custom-en", name: "翻成英文", builtin: false, content: "Translate the draft into natural English." },
        ]
      : []),
  ],
  activeTemplateId: demo ? "custom-code" : "builtin-default",
  selectedAppearanceId: demo ? "pet-calico" : "app-icon",
  petAssets: demo
    ? [
        { id: "pet-calico", name: "三花猫", path: "pets/pet-calico.zip", entry: "idle.gif", animations: ["idle.gif", "打招呼.gif", "敲键盘.gif", "撒娇.gif", "撒娇2.gif", "睡觉.gif"], source: "D:\\素材\\伴侣\\三花猫-v3-最终.zip", sizeBytes: 24_530_000, importedAt: minutesAgo(9000), lastUsedAt: minutesAgo(10) },
        { id: "pet-typing", name: "键盘三花", path: "pets/pet-typing.gif", entry: "typing.gif", animations: ["typing.gif"], sizeBytes: 3_200_000, importedAt: minutesAgo(8000), lastUsedAt: minutesAgo(600) },
        { id: "pet-idea", name: "灵感三花", path: "pets/pet-idea.gif", entry: "idea.gif", animations: ["idea.gif"], importedAt: minutesAgo(7000), lastUsedAt: minutesAgo(1200) },
        { id: "pet-cheer", name: "三花猫-欢呼-2026春节限定版", path: "pets/pet-cheer.gif", entry: "cheer.gif", animations: ["cheer.gif"], importedAt: minutesAgo(6000), lastUsedAt: minutesAgo(3000) },
        { id: "pet-sit", name: "坐姿三花", path: "pets/pet-sit.gif", entry: "sit.gif", animations: ["sit.gif"], importedAt: minutesAgo(5000) },
        { id: "pet-question", name: "问号三花", path: "pets/pet-question.gif", entry: "q.gif", animations: ["q.gif"], importedAt: minutesAgo(4000) },
        { id: "pet-chubby", name: "胖三花", path: "pets/pet-chubby.gif", entry: "c.gif", animations: ["c.gif"], importedAt: minutesAgo(3000) },
        { id: "pet-clawd", name: "clawd", path: "C:\\Users\\demo\\Downloads\\clawd.zip", entry: "idle.gif", animations: ["idle.gif"], importedAt: minutesAgo(2000), missing: true },
      ]
    : [],
  petScale: 100,
  petWander: false,
  petRandomActions: false,
  petGravity: true,
  petHidden: false,
  shortcutsPaused: false,
  shortcuts: (defaultShortcuts as Array<{ action: ShortcutAction; macos: string | null; other: string | null }>)
    .filter(({ action }) => previewOs === "linux" || action !== "scrolling")
    .map(({ action, macos, other }) => ({
      action,
      accelerator: demo ? demoShortcuts[action] ?? null : (previewOs === "macos" ? macos : other),
    })),
  snapshotFormat: "png",
  saveDir: demo ? "D:\\Dropbox\\工作\\2026\\截图归档\\应用快照\\原始文件" : "",
  recordingDir: "",
  shutterSound: "crisp",
  customSoundPath: null,
  launchOnBoot: false,
  includeCursor: false,
  recordSystemAudio: demo,
  recordMicrophone: false,
};

const demoApps: Array<[string, number, number, number]> = [
  ["Visual Studio Code — HistoryPage.tsx — 应用快照", 1920, 1080, 412_000],
  ["微信", 1100, 780, 96_000],
  ["Google Chrome", 1280, 6400, 2_800_000],
  ["Windows Terminal", 1200, 700, 64_000],
  ["Q3 预算-终版-改2.xlsx - Excel", 2560, 1440, 1_100_000],
  ["记事本", 640, 480, 18_000],
  ["飞书", 1440, 900, 388_000],
  ["Microsoft Edge", 3840, 2160, 5_600_000],
  ["资源管理器", 800, 600, 120_000],
  ["PowerShell", 1100, 620, 80_000],
  ["画图", 1024, 768, 210_000],
];

let snapshots: SnapshotRecord[] = demo
  ? Array.from({ length: demoSnapshotCount }, (_, index) => {
      const [appName, width, height, sizeBytes] = demoApps[index % demoApps.length];
      const minutes = index < 4 ? [6, 33, 165, 254][index] : index < 8 ? 60 * 24 + index * 70 : 60 * 24 * 3 + index * 40;
      return { id: `snap-${index}`, fileName: `snap-${index}.png`, appName, width, height, sizeBytes, createdAt: minutesAgo(minutes), appId: demoAppId(appName) };
    })
  : [];

/** 演示录屏：和截图按时间混排。画面尺寸/时长由前端 video 元素量，这里只给文件信息 */
let recordings: RecordingRecord[] = demo
  ? [
      { id: "rec-chrome", fileName: "应用快照-2026-11-12_09-40-00.mp4", appName: "Google Chrome", sizeBytes: 2_627, createdAt: minutesAgo(20), appId: demoAppId("Google Chrome") },
      { id: "rec-wechat", fileName: "应用快照-2026-11-11_15-10-00.mp4", appName: "微信", sizeBytes: 2_276, createdAt: minutesAgo(60 * 24 + 40), appId: demoAppId("微信") },
      { id: "rec-terminal", fileName: "Snapshot-2026-11-09_10-05-00.mp4", appName: "Windows Terminal", sizeBytes: 2_742, createdAt: minutesAgo(60 * 24 * 3 + 120), appId: demoAppId("Windows Terminal") },
    ]
  : [];

let promptHistory: PromptHistoryEntry[] = demo
  ? [
      {
        id: "prompt-demo-1",
        createdAt: minutesAgo(33),
        template: "代码修改任务",
        original: "把历史页按日期分组，空状态也写清楚。",
        polished: "修改 src/pages/HistoryPage.tsx：将历史记录按日期分组展示；每组显示日期与记录数量；为空时说明如何生成第一条记录。保持现有数据结构与交互，不修改 Rust 命令。",
      },
      {
        id: "prompt-demo-2",
        createdAt: minutesAgo(180),
        template: "清晰、可执行",
        original: "检查右键菜单，去掉搜索框和打开主窗口。",
        polished: "检查右键桌宠打开的快捷菜单，移除搜索框及其筛选、粘贴润色逻辑，同时移除“打开主窗口”入口；保留窗口截图、区域截图、录屏和润色动作，并保持键盘上下选择、回车执行与 Esc 关闭可用。",
      },
    ]
  : [];

let savedPrompts: SavedPrompt[] = demo
  ? [
      {
        id: "saved-prompt-demo-1",
        title: "代码审查",
        content: "请审查这段代码，优先找出会导致错误、数据丢失或安全问题的缺陷，并给出具体修复建议。",
        createdAt: minutesAgo(180),
        updatedAt: minutesAgo(18),
      },
      {
        id: "saved-prompt-demo-2",
        title: "结构化会议记录",
        content: "把下面的会议内容整理成：结论、待办、负责人、截止时间。只保留明确出现的信息。",
        createdAt: minutesAgo(320),
        updatedAt: minutesAgo(95),
      },
    ]
  : [];

const capabilities: PlatformCapabilities = {
  // `?os=macos` / `?demo&os=macos` 可预览不同平台的界面差异
  os: previewOs,
  displayServer: previewOs === "linux" ? "X11" : "desktop",
  recording: { available: true },
  recordingSystemAudio: { available: true },
  recordingMicrophone: { available: true },
  autostart: { available: true },
  ...(previewOs === "linux" ? { scrolling: { available: true } } : {}),
  includeCursor: { available: true },
  textRecognition: { available: true },
  region: { available: true },
  clipboardHistory: { available: true },
};

let clipboardHistory = demo
  ? [
      { id: "clip-demo-1", createdAt: minutesAgo(6), kind: "text" as const, text: "npm run check 通过后再合并到 main，并替换 /Applications 里的安装包。", width: 0, height: 0, hash: "demo-1" },
      { id: "clip-demo-2", createdAt: minutesAgo(45), kind: "image" as const, text: "", width: 1280, height: 800, hash: "demo-2" },
      { id: "clip-demo-3", createdAt: minutesAgo(60 * 26), kind: "text" as const, text: "https://github.com/Maxwilldoit/Snapshot", width: 0, height: 0, hash: "demo-3" },
    ]
  : [];

const idleRecording = { phase: "idle", target: null, startedAt: null };
const defaultSnapshotDir = () => (demo ? "D:\\Dropbox\\工作\\2026\\截图归档\\应用快照\\原始文件" : "~/Pictures/Snapshot");
const defaultRecordingDir = "~/Downloads/Snapshot/Recordings";
let trashEntries: TrashEntry[] = [];
let trashSequence = 0;

function moveToTrash(ids: string[], kind: TrashEntry["kind"]) {
  const trashedAt = Date.now();
  if (kind === "snapshot") {
    const moved = snapshots.filter((record) => ids.includes(record.id));
    trashEntries.unshift(...moved.map((record) => ({ id: `trash-${++trashSequence}`, trashedAt, kind, record } as const)));
    snapshots = snapshots.filter((record) => !ids.includes(record.id));
    return;
  }
  const moved = recordings.filter((record) => ids.includes(record.id));
  trashEntries.unshift(...moved.map((record) => ({ id: `trash-${++trashSequence}`, trashedAt, kind, record } as const)));
  recordings = recordings.filter((record) => !ids.includes(record.id));
}

/** 改设置的命令在预览里也要「生效」，页面才能照常来回切换 */
function update(patch: Partial<Settings>): Settings {
  settings = { ...settings, ...patch };
  return structuredClone(settings);
}

let regionUrl = "";
let lockedPins: string[] = [];
async function handle(command: string, payload?: InvokeArgs): Promise<unknown> {
  // 入参形状由 backend.ts 那一侧的类型保证，这里只是假后端，不再重复校验
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const args = (payload ?? {}) as Record<string, any>;
  if (windowLabel === "pet") {
    // The preview uses one virtual screen, independent of the user's desktop.
    switch (command) {
      case "plugin:window|scale_factor": return 1;
      case "plugin:window|outer_position": return { x: petBounds.x, y: petBounds.y };
      case "plugin:window|outer_size": return { width: petBounds.width, height: petBounds.height };
      case "plugin:window|set_position": Object.assign(petBounds, args.value.position); return;
      case "plugin:window|set_size": Object.assign(petBounds, args.value.size); return;
      case "plugin:window|current_monitor":
      case "plugin:window|available_monitors": {
        const area = { position: { x: 0, y: 0 }, size: { width: window.innerWidth, height: window.innerHeight } };
        const monitor = { ...area, name: "Preview", scaleFactor: 1, workArea: area };
        return command === "plugin:window|current_monitor" ? monitor : [monitor];
      }
      case "set_pet_bounds": {
        const { x, y, width, height, shiftX, shiftY, canvas } = args;
        Object.assign(petBounds, { x, y, width, height });
        return canvas ? { x: canvas.left - shiftX, y: canvas.top - shiftY } : { x: 0, y: 0 };
      }
    }
  }
  switch (command) {
    case "load_settings":
      return structuredClone(settings);
    case "save_prompt_settings": {
      const input = { ...args.input };
      delete input.apiKey;
      return update(input);
    }
    case "clear_api_key":
      return update({ hasApiKey: false });
    case "save_preferences":
      return update(args.prefs);
    case "import_custom_sound":
      return update({ shutterSound: "custom", customSoundPath: args.path });
    case "save_shortcuts":
      return update({ shortcuts: args.shortcuts });
    case "set_shortcuts_paused":
      return update({ shortcutsPaused: args.paused });
    case "select_pet_appearance":
      return update({
        selectedAppearanceId: args.id,
        petHidden: false,
        petAssets: settings.petAssets.map((asset) => (asset.id === args.id ? { ...asset, lastUsedAt: Date.now() } : asset)),
      });
    case "hide_pet":
      return update({ petHidden: true });
    case "prepare_pet_catalog":
      return;
    case "show_pet_catalog": {
      const url = new URL(window.location.href);
      url.searchParams.set("window", "pet-catalog");
      const catalog = window.open(url, "snapshot-pet-catalog", "popup,width=920,height=720");
      if (!catalog) throw new Error("请允许弹出素材库窗口");
      catalog.focus();
      return;
    }
    case "fetch_pet_catalog":
      await new Promise((resolve) => setTimeout(resolve, 350));
      return structuredClone(catalogFixtures);
    case "install_catalog_pet": {
      const item = catalogFixtures.find((asset) => asset.id === args.id);
      if (!item) throw new Error("演示素材不存在，请刷新素材库");
      await new Promise((resolve) => setTimeout(resolve, 700));
      const source = `https://github.com/Maxwilldoit/Pets#${item.id}`;
      const existing = settings.petAssets.find((asset) => asset.source === source);
      const asset: PetAsset = {
        id: existing?.id ?? `catalog-${item.id}`,
        name: existing?.name ?? item.name,
        path: `preview/${item.file}`,
        entry: "preview.svg",
        animations: ["preview.svg"],
        source,
        sizeBytes: item.sizeBytes,
        importedAt: existing?.importedAt ?? Date.now(),
        lastUsedAt: Date.now(),
      };
      return update({
        selectedAppearanceId: asset.id,
        petHidden: false,
        petAssets: existing ? settings.petAssets.map((pet) => pet.id === existing.id ? asset : pet) : [...settings.petAssets, asset],
      });
    }
    case "add_pet_assets": {
      const taken = new Set(settings.petAssets.map((asset) => asset.name));
      const added = (args.paths as string[]).map((path, index) => {
        const stem = (path.split(/[\\/]/).pop() ?? "伴侣").replace(/\.[^.]+$/, "");
        let name = stem;
        for (let sequence = 2; taken.has(name); sequence++) name = `${stem} ${sequence}`;
        taken.add(name);
        return {
          id: `pet-${Date.now()}-${index}`,
          name,
          path,
          entry: "",
          animations: [],
          importedAt: Date.now(),
          lastUsedAt: Date.now(),
        };
      });
      const next = update({ selectedAppearanceId: added[added.length - 1]?.id ?? settings.selectedAppearanceId, petHidden: false, petAssets: [...settings.petAssets, ...added] });
      return { settings: next, imported: added.length, failed: [] };
    }
    case "delete_pet_asset":
      return update({
        selectedAppearanceId: settings.selectedAppearanceId === args.id ? "app-icon" : settings.selectedAppearanceId,
        petAssets: settings.petAssets.filter((asset) => asset.id !== args.id),
      });
    case "default_prompt":
      return BUILTIN_PROMPT;
    case "fetch_models":
      return ["gpt-4.1", "gpt-4.1-mini", "gpt-4o-mini"];
    case "get_previous_app":
      return { id: null, pid: null, name: "上一个应用", title: "等待切换应用" };
    case "overlay_status": {
      const pinned = windowLabel.startsWith("pin-");
      return { pinned, visible: pinned, locked: lockedPins };
    }
    case "set_pin_locked":
      lockedPins = args.locked ? [windowLabel] : [];
      await emit("overlays-changed", { pinned: true, visible: true, locked: lockedPins });
      return;
    case "current_region": {
      const record = snapshots[0];
      if (!record) return null;
      const { width, height } = record;
      const image = new Image();
      image.src = demoSnapshotImage(record);
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
      const ctx = canvas.getContext("2d")!;
      ctx.drawImage(image, 0, 0);
      if (regionUrl) URL.revokeObjectURL(regionUrl);
      regionUrl = URL.createObjectURL(new Blob([ctx.getImageData(0, 0, width, height).data]));
      return { id: 1, width, height, text: true };
    }
    case "cancel_region": case "finish_region":
      URL.revokeObjectURL(regionUrl);
      return;
    case "pin_snapshot": case "show_overlay": return;
    case "capture_window":
    case "run_action":
      if (args.action === "pin" && !snapshots.length) throw new Error("请先截一张图");
      return "预览模式下不会读取系统窗口";
    case "open_recording_location":
    case "start_recording":
    case "stop_recording":
    case "get_recording_status":
      return idleRecording;
    case "polish_clipboard":
      return "预览模式下不会访问剪贴板";
    case "read_clipboard_text":
      return "帮我把历史页按日期分一下组，长截图别裁成方的，名字太长就截断";
    case "polish_text":
      await new Promise((resolve) => setTimeout(resolve, 600));
      return `【预览模式：未调用模型】\n\n${String(args.text).trim()}`;
    case "open_snapshots_dir":
    case "get_snapshot_dir":
      return settings.saveDir || defaultSnapshotDir();
    case "open_recordings_dir":
    case "get_recording_dir":
      return settings.recordingDir || (settings.saveDir ? settings.saveDir + "/Recordings" : defaultRecordingDir);
    case "set_app_language":
      return undefined;
    case "launchpad_state":
      return { apps: [], order: [], folders: [] };
    case "set_media_flags": {
      const record = (args.kind === "snapshot" ? snapshots : recordings).find((item) => item.id === args.id);
      if (record) { record.favorite = args.favorite; record.pinned = args.pinned; }
      return;
    }
    case "copy_image_text": return;
    case "search_image_text": {
      const query = String(args.query).trim().toLowerCase();
      if (!query) return {};
      const terms = [...new Set(query.split(/\s+/))];
      const keys = terms.length > 1 && terms.length <= 8 ? [query, ...terms] : [query];
      return Object.fromEntries(keys.map((key) => {
        const parts = key.split(/\s+/);
        return [key, snapshots.filter((item) => {
          const text = (item.appName + " " + item.width + " × " + item.height).toLowerCase();
          return parts.every((part) => text.includes(part));
        }).map((item) => item.id)];
      }));
    }
    case "history_storage": return {trash:trashEntries.reduce((sum, item) => sum + item.record.sizeBytes, 0), thumbnails: 0, ocr: 0};
    case "clear_thumbnails": return;
    case "list_snapshots":
      return structuredClone(snapshots);
    case "list_recordings":
      return structuredClone(recordings);
    case "delete_prompt_history":
      promptHistory = promptHistory.filter((item) => !(args.ids as string[]).includes(item.id));
      return;
    case "list_prompt_history":
      return structuredClone(promptHistory);
    case "list_clipboard_history":
      return structuredClone(clipboardHistory);
    case "delete_clipboard_history":
      clipboardHistory = clipboardHistory.filter((item) => !(args.ids as string[]).includes(item.id));
      return;
    case "copy_clipboard_history": {
      const source = clipboardHistory.find((item) => item.id === args.id);
      if (!source) throw new Error("这条剪贴板记录已被删除");
      const now = Date.now();
      const created = {
        ...source,
        id: `clip-preview-${now}-${clipboardHistory.length + 1}`,
        createdAt: now,
      };
      const limit = 500;
      clipboardHistory = [created, ...clipboardHistory].slice(0, limit);
      return { entry: structuredClone(created), limit };
    }
    case "list_saved_prompts":
      return structuredClone(savedPrompts);
    case "save_saved_prompt": {
      const input = args.input as { id?: string | null; title: string; content: string };
      if (!input.content.trim()) throw new Error("Prompt 内容不能为空");
      const now = Date.now();
      const current = savedPrompts.find((prompt) => prompt.id === input.id);
      if (current) {
        savedPrompts = savedPrompts.map((prompt) => prompt.id === current.id
          ? { ...prompt, title: input.title.trim() || prompt.title, content: input.content, updatedAt: now }
          : prompt);
      } else {
        savedPrompts = [
          {
            id: `saved-prompt-preview-${now}`,
            title: input.title.trim() || input.content.trim().split("\n")[0].slice(0, 80),
            content: input.content,
            createdAt: now,
            updatedAt: now,
          },
          ...savedPrompts,
        ];
      }
      return structuredClone(savedPrompts);
    }
    case "delete_saved_prompt":
      savedPrompts = savedPrompts.filter((prompt) => prompt.id !== args.id);
      return structuredClone(savedPrompts);
    case "delete_snapshots":
    case "delete_recordings":
      moveToTrash(args.ids, command === "delete_snapshots" ? "snapshot" : "recording");
      return emit("trash-added");
    case "list_trash":
      return structuredClone(trashEntries);
    case "restore_trash": {
      const entry = trashEntries.find((item) => item.id === args.id);
      if (entry?.kind === "snapshot") snapshots.push(entry.record);
      if (entry?.kind === "recording") recordings.push(entry.record);
      trashEntries = trashEntries.filter((item) => item.id !== args.id);
      return undefined;
    }
    case "purge_trash":
      trashEntries = trashEntries.filter((item) => !args.ids.includes(item.id));
      return undefined;
    case "copy_snapshot":
      return translate(getActiveLanguage(), "预览模式下不会写剪贴板");
    case "annotate_snapshot":
      throw new Error(translate(getActiveLanguage(), "请在桌面应用中打开标注窗口"));
    case "get_annotate_session": {
      const record = snapshots[0];
      return record ? { id: 1, title: record.appName, imageData: demoSnapshotImage(record) } : null;
    }
    case "commit_markup":
      return null;
    case "list_capturable_windows":
      return demo
        ? [
            { id: 1, pid: 1, appName: "Visual Studio Code", title: "HistoryPage.tsx — 应用快照", minimized: false },
            { id: 2, pid: 2, appName: "Google Chrome", title: "Tauri 2 · Window Customization", minimized: false },
            { id: 3, pid: 3, appName: "微信", title: "微信", minimized: true },
          ]
        : [];
    case "get_shortcut_conflicts":
      return demo && !settings.shortcutsPaused ? ["CommandOrControl+Alt+R"] : [];
    case "platform_capabilities":
      return capabilities;
    default:
      // 窗口控制、对话框、事件订阅、剪贴板写入等：预览里什么都不做
      return undefined;
  }
}

export function installPreviewBackend() {
  mockWindows(windowLabel);
  mockConvertFileSrc("windows");
  // 导入演示素材后，舞台与形象架也使用同一张内嵌预览图。
  const internals = (window as unknown as { __TAURI_INTERNALS__: { convertFileSrc: (path: string, protocol?: string) => string } }).__TAURI_INTERNALS__;
  const convertFileSrc = internals.convertFileSrc;
  internals.convertFileSrc = (path, protocol) => {
    const [kind, id] = path.split("/");
    if (protocol === "media") {
      if (kind === "region") return regionUrl;
      if (kind === "snapshot" || kind === "thumb") {
        if (id.startsWith("snap-")) {
          const idx = Number.parseInt(id.slice(5), 10);
          const fast = snapshots[idx];
          if (fast?.id === id) return demoSnapshotImage(fast);
        }
        const record = snapshots.find((item) => item.id === id);
        if (record) return demoSnapshotImage(record);
      }
      if (kind === "trash-thumb" || kind === "trash-image") {
        const entry = trashEntries.find((item) => item.id === id);
        if (entry?.kind === "snapshot") return demoSnapshotImage(entry.record);
      }
      if (kind === "recording" && demoVideos[id]) return demoVideos[id];
      if (kind === "clipboard" || kind === "clipboard-thumb") {
        const entry = clipboardHistory.find((item) => item.id === id);
        if (entry) return demoSnapshotImage({ id: entry.id, appName: "Clipboard", width: entry.width, height: entry.height } as never);
      }
      // 历史角标：app-icon/<size>/<id>，id 是余下整段（可含斜杠），按它取一张演示图标
      if (kind === "app-icon" || kind === "app-name-icon") return demoAppIcon(path.split("/").slice(2).join("/"));
      if (kind === "pet" || kind === "pet-thumb") {
        const asset = settings.petAssets.find((item) => item.id === id);
        const item = catalogFixtures.find((fixture) => asset?.source === `https://github.com/Maxwilldoit/Pets#${fixture.id}`);
        if (item) return item.previewUrl;
        if (asset && !asset.missing) {
          const index = settings.petAssets.indexOf(asset);
          return demoPetImage(demoPetColors[index % demoPetColors.length]);
        }
      }
    }
    return convertFileSrc(path, protocol);
  };
  mockIPC(handle, { shouldMockEvents: true });
}
