import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { LaunchpadView } from "./launchpad";
import type {
  CapturableWindow,
  ClipboardHistoryEntry,
  ExcludedApp,
  PetCatalogAsset,
  PetImportResult,
  PetEvent,
  PlatformCapabilities,
  PreviousApp,
  PromptHistoryEntry,
  RecordingRecord,
  RecordingStatus,
  SavedPrompt,
  Settings,
  ShortcutBinding,
  SnapshotRecord,
  TrashEntry,
} from "../types";

export const setInterfaceLanguage = (language: "zh" | "en") =>
  invoke<void>("set_app_language", { language });

// 前端调用后端的全部入口。浏览器预览时的假数据不在这里，见 preview.ts；
// 图片与音频不走这里，而是由页面按地址直接取，见 media.ts。

export const loadSettings = () => invoke<Settings>("load_settings");

export const savePromptSettings = (input: {
  baseUrl: string;
  model: string;
  apiKey: string | null;
  activeTemplateId: string;
  templates: Settings["templates"];
}) => invoke<Settings>("save_prompt_settings", { input });

export const clearApiKey = () => invoke<Settings>("clear_api_key");

/** 内置规则的原文（「恢复原文」用） */
export const defaultPrompt = () => invoke<string>("default_prompt");

export const fetchModels = (baseUrl: string, apiKey: string | null) =>
  invoke<string[]>("fetch_models", { baseUrl, apiKey });

export const selectPetAppearance = (id: string) => invoke<Settings>("select_pet_appearance", { id });

/** 把桌宠整个收起来：选中的形象保留，应用照常运行；再选任意形象即恢复显示 */
export const hidePet = () => invoke<Settings>("hide_pet");

/** 一次导入多个；坏的那几个单独列在 failed 里，不连累其它 */
export const addPetAssets = (paths: string[]) => invoke<PetImportResult>("add_pet_assets", { paths });

/** 只在用户打开素材库时请求；下载、校验与导入都交给后端 */
export const fetchPetCatalog = (refresh = false) =>
  invoke<PetCatalogAsset[]>("fetch_pet_catalog", { refresh });

export const onPetCatalogChanged = (callback: (assets: PetCatalogAsset[]) => void) =>
  listen<PetCatalogAsset[]>("pet-catalog-changed", ({ payload }) => callback(payload));

export const preparePetCatalog = () => invoke<void>("prepare_pet_catalog");
export const showPetCatalog = () => invoke<void>("show_pet_catalog");

export const installCatalogPet = (id: string) => invoke<Settings>("install_catalog_pet", { id });

export const deletePetAsset = (id: string) => invoke<Settings>("delete_pet_asset", { id });

/**
 * 窗口比平时那个方窗多出来的偏移（物理像素）。
 * 放大去容纳扣篮之类的动作时先设上，Moved 存位置时会减掉它。
 */
export const setPetFrameShift = (x: number, y: number) => invoke<void>("set_pet_frame_shift", { x, y });

/** macOS: crop a stable WebView and move the tight window in one native update.
 * Returns the WebView's top-left relative to the native window for hit testing. */
export const setPetBounds = (bounds: {
  x: number; y: number; width: number; height: number; shiftX: number; shiftY: number;
  canvas: { left: number; top: number; width: number; height: number } | null;
}) => invoke<{ x: number; y: number }>("set_pet_bounds", bounds);

/** 桌宠当前画面在窗口中的实际矩形；窗口外的透明区域交给下面的应用处理。 */
export const setPetHitbox = (x: number, y: number, width: number, height: number) =>
  invoke<void>("set_pet_hitbox", { x, y, width, height });

/** 一轮 GIF 的时长（毫秒），用于在动作完整播放一次后回到待机 */
export const petAnimationDuration = (id: string, entry: string) =>
  invoke<number>("pet_animation_duration", { id, entry });

/** 后端校验并落盘；未暂停时还会注册，有键注册不上时整组不生效、不保存 */
export const saveShortcuts = (shortcuts: ShortcutBinding[]) =>
  invoke<Settings>("save_shortcuts", { shortcuts });

/** 已注册的组合键可能被操作系统截走，录入时从原生回调接收。 */
export const setShortcutCapture = (onKey: ((accelerator: string) => void) | null) =>
  invoke<void>("set_shortcut_capture", { channel: onKey ? new Channel<string>(onKey) : null });

/** 启动时没能注册上的键（启动那一刻网页还没加载，只能事后来取） */
export const getShortcutConflicts = () => invoke<string[]>("get_shortcut_conflicts");

export const savePreferences = (prefs: Partial<Settings>) =>
  invoke<Settings>("save_preferences", { prefs });

/** 把选中的音效复制进应用数据目录并设为快门声；之后只播那份副本 */
export const importCustomSound = (path: string) => invoke<Settings>("import_custom_sound", { path });

export const getPreviousApp = () => invoke<PreviousApp>("get_previous_app");

export const listWindows = () => invoke<CapturableWindow[]>("list_capturable_windows");

/** macOS 专用：仅在用户点击授权按钮时请求屏幕录制权限。 */
export const authorizeScreenCapture = () => invoke<boolean>("authorize_screen_capture");


/**
 * 输入框里执行会截屏的动作：后端先把输入框藏起来再动手。
 * action 为 "capture" 时截 targetId 指定的窗口；其余同全局快捷键的动作名。
 */
export const runAction = (action: string, targetId?: number) =>
  invoke<string>("run_action", { action, targetId: targetId ?? null });

export const startRecording = (targetId?: number) =>
  invoke<RecordingStatus>("start_recording", { targetId: targetId ?? null });
export const stopCurrentRecording = (startedAt: number) =>
  invoke<RecordingStatus>("stop_recording", { startedAt });
export const openRecordingLocation = (id: string) => invoke<void>("open_recording_location", { id });

export const setMediaFlags = (kind: "snapshot" | "recording", id: string, favorite: boolean, pinned: boolean) =>
  invoke<void>("set_media_flags", { kind, id, favorite, pinned });
export const copyImageText = (id: string) => invoke<void>("copy_image_text", { id });
type ImageTextMatches = Record<string, string[]>;
export const searchImageText = (query: string) => invoke<ImageTextMatches>("search_image_text", { query });
export const onTextIndexChanged = (callback: () => void) => listen("text-index-changed", () => callback());
export const historyStorage = () => invoke<{ trash: number; thumbnails: number; ocr: number }>("history_storage");
export const clearThumbnails = () => invoke<void>("clear_thumbnails");
export const pinSnapshot = (id: string) => invoke<void>("pin_snapshot", { id });
export type OverlayStatus = { pinned: boolean; visible: boolean; locked: string[] };
export const overlayStatus = () => invoke<OverlayStatus>("overlay_status");
export const onOverlaysChanged = (callback: (status: OverlayStatus) => void) =>
  listen<OverlayStatus>("overlays-changed", ({ payload }) => callback(payload));
export const setPinLocked = (locked: boolean) => invoke<void>("set_pin_locked", { locked });

export const getRecordingStatus = () => invoke<RecordingStatus>("get_recording_status");

/** 桌宠的语义反馈；一次性事件错过即可，持续状态由设置和录制状态查询补齐 */
export const onPetEvent = (callback: (event: PetEvent) => void) =>
  listen<PetEvent>("pet-event", ({ payload }) => callback(payload));


/** 不给 templateId 就用当前生效的规则 */
export const polishText = (text: string, templateId?: string | null) =>
  invoke<string>("polish_text", { text, templateId: templateId ?? null });

export const showQuickMenu = (x: number, y: number) => invoke<void>("show_quick_menu", { x, y });

export const showLaunchpad = (x: number, y: number) => invoke<void>("show_launchpad", { x, y });

export const hideLaunchpad = () => invoke<void>("hide_launchpad");

export const launchpadState = () => invoke<LaunchpadView>("launchpad_state");

export const saveLaunchpad = (layout: { order: string[]; folders: { id: string; name: string; appIds: string[] }[] }) =>
  invoke<void>("save_launchpad", layout);

export const launchApp = (id: string) => invoke<void>("launch_app", { id });

export const onLaunchpadOpened = (callback: () => void) => listen("launchpad-opened", () => callback());

export const hideQuickMenu = () => invoke<void>("hide_quick_menu");

/** 输入框窗口按页面内容的实际高度收放 */
export const resizeQuickMenu = (width: number, height: number) =>
  invoke<void>("resize_quick_menu", { width, height });

export const onSettingsChanged = (callback: (settings: Settings) => void) =>
  listen<Settings>("settings-changed", ({ payload }) => callback(payload));

export const onPreviousAppChanged = (callback: (app: PreviousApp) => void) =>
  listen<PreviousApp>("previous-app-changed", ({ payload }) => callback(payload));

export type CaptureShot = {
  shutterSound: Settings["shutterSound"];
  customSoundPath: string | null;
  shotId: string;
  startedAtMs: number;
  sentAtMs: number;
  trace: boolean;
};

/** 原图已经拿到；不等历史、缩略图或剪贴板完成。 */
export const onCaptureShot = (callback: (payload: CaptureShot) => void) =>
  listen<CaptureShot>("capture-shot", ({ payload }) => callback(payload));

export const listSnapshots = () => invoke<SnapshotRecord[]>("list_snapshots");

export const openSnapshotsDir = () => invoke<string>("open_snapshots_dir");

export const getSnapshotDir = () => invoke<string>("get_snapshot_dir");

export const openRecordingsDir = () => invoke<string>("open_recordings_dir");

export const getRecordingDir = () => invoke<string>("get_recording_dir");

/** 删掉选中的若干张；「全选再删」就是清空。返回删完后的列表 */
export const deleteSnapshots = (ids: string[]) => invoke<void>("delete_snapshots", { ids });

/** 历史页的录像：后端扫保存目录，新的在前；正在录的那段不在内 */
export const listRecordings = () => invoke<RecordingRecord[]>("list_recordings");

/** 删掉选中的几段录像，返回删完后的列表 */
export const deleteRecordings = (ids: string[]) => invoke<void>("delete_recordings", { ids });

export const listTrash = () => invoke<TrashEntry[]>("list_trash");
export const onTrashAdded = (callback: () => void) => listen("trash-added", () => callback());
export const restoreTrash = (id: string) => invoke<void>("restore_trash", { id });
export const purgeTrash = (ids: string[]) => invoke<void>("purge_trash", { ids });

/** 把历史里的一张重新放回剪贴板 */
export const copySnapshot = (id: string) => invoke<string>("copy_snapshot", { id });

export const annotateSnapshot = (id: string) => invoke<void>("annotate_snapshot", { id });

/** 截图入库或被删后，后端广播一次，列表据此刷新 */
export const onSnapshotsChanged = (callback: (record?: SnapshotRecord) => void) => listen<SnapshotRecord | null>("snapshots-changed", ({ payload }) => callback(payload ?? undefined));

/** 录完一段或删掉录像后，后端广播一次，历史页据此刷新 */
export const onRecordingsChanged = (callback: () => void) => listen("recordings-changed", () => callback());

export const deletePromptHistory = (ids: string[]) => invoke<void>("delete_prompt_history", { ids });
export const listPromptHistory = () => invoke<PromptHistoryEntry[]>("list_prompt_history");

export const showPromptLibrary = () => invoke<void>("show_prompt_library");

export const listSavedPrompts = () => invoke<SavedPrompt[]>("list_saved_prompts");

export const saveSavedPrompt = (input: { id?: string | null; title: string; content: string }) =>
  invoke<SavedPrompt[]>("save_saved_prompt", { input });

export const deleteSavedPrompt = (id: string) =>
  invoke<SavedPrompt[]>("delete_saved_prompt", { id });

export const onPromptLibraryOpened = (callback: () => void) =>
  listen("prompt-library-opened", () => callback());

export const onPromptHistoryChanged = (callback: () => void) =>
  listen("prompt-history-changed", () => callback());

export const copyText = (text: string) => invoke<void>("copy_text", { text });

export const readClipboardText = () => invoke<string>("read_clipboard_text");

export const listClipboardApps = () => invoke<ExcludedApp[]>("list_clipboard_apps");

export const listClipboardHistory = () => invoke<ClipboardHistoryEntry[]>("list_clipboard_history");

export const deleteClipboardHistory = (ids: string[]) => invoke<void>("delete_clipboard_history", { ids });

export type ClipboardAppend = { entry: ClipboardHistoryEntry; limit: number };

export const copyClipboardHistory = (id: string) =>
  invoke<ClipboardAppend | null>("copy_clipboard_history", { id });

export const onClipboardHistoryChanged = (callback: (change: ClipboardAppend) => void) =>
  listen<ClipboardAppend>("clipboard-history-changed", ({ payload }) => callback(payload));

export const onRecordingChanged = (callback: (status: RecordingStatus) => void) =>
  listen<RecordingStatus>("recording-changed", ({ payload }) => callback(payload));

type PaletteMode = "capture" | "record" | "region" | null;
export const onPaletteOpened = (callback: (mode: PaletteMode) => void) =>
  listen<PaletteMode>("palette-opened", ({ payload }) => callback(payload ?? null));

export const platformCapabilities = () => invoke<PlatformCapabilities>("platform_capabilities");
