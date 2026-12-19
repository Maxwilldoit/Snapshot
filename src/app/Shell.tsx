import { LITE } from "../lib/edition";
import { useCallback, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { GalleryVerticalEnd, Keyboard, PanelsTopLeft, Plus, Scan, Square, Trash2 } from "lucide-react";
import { errorText, useApp } from "./context";
import type { LibraryPage } from "./pageCache";
import { purgeTrash, runAction, selectPetAppearance, stopCurrentRecording } from "../lib/backend";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { Menu, MenuItem } from "../components/Menu";
import { WindowControls } from "../components/WindowTitleBar";
import { usePetImport } from "./usePetImport";
import type { NavPage, PetAsset, PlatformCapabilities } from "../types";
import { useI18n } from "../lib/i18n";

/** 没有系统标题栏：macOS 上画成侧栏左上角的红黄绿，其余平台是工具栏最右边的三个按钮 */
function isMacWindow(caps: PlatformCapabilities | null) {
  if (caps?.os) return caps.os === "macos";
  return typeof navigator !== "undefined" && /Mac/i.test(navigator.platform ?? "");
}

/** 窗口按钮放在哪儿由平台决定：调用方只说「我是侧栏顶上」还是「我是工具栏末尾」 */
export function WindowChrome({ placement }: { placement: "sidebar" | "toolbar" }) {
  const { caps, notify } = useApp();
  const { t } = useI18n();
  const mac = isMacWindow(caps);
  if (placement === "sidebar") {
    return (
      <div className="mw-side-top" data-tauri-drag-region>
        {mac ? <WindowControls variant="mac" onError={(message) => notify(message, "error")} /> : (
          <span className="mw-app-name" data-tauri-drag-region>{t("应用快照")}{LITE && " Lite"}</span>
        )}
        {mac && LITE && <span className="mw-lite-name" data-tauri-drag-region>Lite</span>}
      </div>
    );
  }
  return mac ? null : <WindowControls onError={(message) => notify(message, "error")} />;
}

/**
 * 每页顶上那一条：标题和本页操作。截图、录屏走桌宠快捷菜单和全局快捷键。
 * 整条可以拖动窗口；按钮本身不拖。
 */
export function Toolbar({ title, lead, children }: { title: ReactNode; lead?: ReactNode; children?: ReactNode }) {
  return (
    <header className="mw-toolbar" data-tauri-drag-region>
      {lead}
      <h1 className="mw-title" data-tauri-drag-region>{title}</h1>
      <span className="mw-fill" data-tauri-drag-region />
      {children && <span className="mw-tools">{children}</span>}
      <WindowChrome placement="toolbar" />
    </header>
  );
}

type NavItem = { page: NavPage; label: string; trailing?: ReactNode };
type LibraryNavItem = { page: LibraryPage; label: string };

/** 侧栏里伴侣的顺序：后导入的在前；导入时间一样就照原顺序。应用图标总在最后 */
function sortedPets(assets: PetAsset[]) {
  return [...assets].sort((a, b) => (b.importedAt ?? 0) - (a.importedAt ?? 0));
}

export function SideNav() {
  const { page, navigate, conflicts, notify, caps, pageCache } = useApp();
  const { t } = useI18n();
  const [libraryMenu, setLibraryMenu] = useState<{
    page: LibraryPage;
    label: string;
    anchor: HTMLElement;
    point?: { x: number; y: number };
  } | null>(null);
  const [confirmTarget, setConfirmTarget] = useState<{
    page: LibraryPage;
    anchor: HTMLElement;
    count: number;
  } | null>(null);
  const [confirming, setConfirming] = useState(false);
  const confirmingRef = useRef(false);

  const activeClearPage = libraryMenu?.page ?? confirmTarget?.page ?? null;
  const getActiveClearState = useCallback(
    () => pageCache.getClearState(activeClearPage),
    [activeClearPage, pageCache],
  );
  const activeClearState = useSyncExternalStore(pageCache.subscribeState, getActiveClearState);

  const closeLibraryMenu = useCallback(() => setLibraryMenu(null), []);

  function openLibraryMenu(entry: LibraryNavItem, anchor: HTMLElement, point?: { x: number; y: number }) {
    if (entry.page === "clipboard" && pageCache.clipboard.getSnapshot().items === null) {
      void pageCache.clipboard.read();
    } else if (entry.page === "trash" && pageCache.trash.getSnapshot().items === null) {
      void pageCache.trash.read();
    }
    setLibraryMenu({ page: entry.page, label: entry.label, anchor, point });
  }

  function clearMenuLabel(target: LibraryPage): string {
    switch (target) {
      case "history":
        return t("清空历史");
      case "clipboard":
        return t("清空剪贴板历史");
      case "prompts":
        return t("清空润色历史");
      case "trash":
        return t("清空回收站");
    }
  }

  function clearDialogCopy(target: LibraryPage, count: number): { title: string; body: string; confirmLabel: string } {
    switch (target) {
      case "history":
        return {
          title: t("清空历史？"),
          body: t("可在资料库的回收站中恢复这些文件。"),
          confirmLabel: t("清空"),
        };
      case "clipboard":
        return {
          title: t("清空剪贴板历史？"),
          body: t("所有记录和图片会被删除，无法恢复。"),
          confirmLabel: t("清空"),
        };
      case "prompts":
        return {
          title: t("清空润色历史？"),
          body: t("将永久删除 {count} 条润色记录，Prompt 库不受影响。", { count }),
          confirmLabel: t("清空"),
        };
      case "trash":
        return {
          title: t("清空回收站？"),
          body: t("文件会从本机一起删掉，没法恢复。"),
          confirmLabel: t("清空回收站"),
        };
    }
  }

  async function confirmClear() {
    if (!confirmTarget || confirmingRef.current || activeClearState.busy) return;
    confirmingRef.current = true;
    setConfirming(true);
    const target = confirmTarget;
    try {
      if (target.page === "history" || target.page === "prompts") {
        await pageCache.clearRegistered(target.page);
      } else if (target.page === "clipboard") {
        const ids = (pageCache.clipboard.getSnapshot().items ?? []).map((entry) => entry.id);
        if (ids.length) await pageCache.removeClipboard(ids);
      } else {
        const ids = (pageCache.trash.getSnapshot().items ?? []).map((entry) => entry.id);
        if (ids.length) await pageCache.runTrash(() => purgeTrash(ids));
      }
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      confirmingRef.current = false;
      setConfirming(false);
      setConfirmTarget(null);
      target.anchor.focus({ preventScroll: true });
    }
  }

  function cancelClear() {
    if (!confirmTarget || confirmingRef.current || activeClearState.busy) return;
    const anchor = confirmTarget.anchor;
    setConfirmTarget(null);
    anchor.focus({ preventScroll: true });
  }

  const library: LibraryNavItem[] = [
    { page: "history", label: t("历史") },
    ...(!LITE && caps?.clipboardHistory?.available ? [{ page: "clipboard" as const, label: t("剪贴板") }] : []),
    ...(!LITE ? [{ page: "prompts" as const, label: t("Prompt") }] : []),
    { page: "trash", label: t("回收站") },
  ];
  const prefs: NavItem[] = [
    { page: "capture", label: LITE ? t("截图和录屏") : t("截图与录制") },
    {
      page: "shortcuts",
      label: t("快捷键"),
      trailing: conflicts.length ? <span className="mw-nav-badge" aria-label={t("{count} 个冲突", { count: conflicts.length })}>{conflicts.length}</span> : null,
    },
  ];

  const libraryItem = (entry: LibraryNavItem) => (
    <button
      key={entry.page}
      type="button"
      className={`nav-item ${page === entry.page ? "is-on" : ""}`}
      aria-current={page === entry.page ? "page" : undefined}
      onClick={() => {
        closeLibraryMenu();
        navigate(entry.page);
      }}
      onContextMenu={(event) => {
        event.preventDefault();
        const point = event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : undefined;
        openLibraryMenu(entry, event.currentTarget, point);
      }}
      onKeyDown={(event) => {
        if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
          event.preventDefault();
          openLibraryMenu(entry, event.currentTarget);
        }
      }}
    >
      {LITE && <NavIcon page={entry.page} />}
      <span className="nav-label">{entry.label}</span>
    </button>
  );

  const item = (entry: NavItem) => (
    <button
      key={entry.page}
      type="button"
      className={`nav-item ${page === entry.page ? "is-on" : ""}`}
      aria-current={page === entry.page ? "page" : undefined}
      onClick={() => {
        closeLibraryMenu();
        navigate(entry.page);
      }}
    >
      {LITE && <NavIcon page={entry.page} />}
      <span className="nav-label">{entry.label}</span>
      {entry.trailing}
    </button>
  );

  const dialog = confirmTarget
    ? clearDialogCopy(confirmTarget.page, activeClearState.count || confirmTarget.count)
    : null;

  return (
    <nav className="side-nav" aria-label={t("主导航")}>
      {LITE && <LiteActions />}
      <div className="nav-group">
        {!LITE && <h2 className="nav-heading">{t("资料库")}</h2>}
        {library.map(libraryItem)}
      </div>
      <div className="nav-group nav-preferences">
        {!LITE && <h2 className="nav-heading">{t("设置")}</h2>}
        {prefs.map(item)}
      </div>
      {!LITE && <Companions closeLibraryMenu={closeLibraryMenu} />}
      {libraryMenu && (
        <Menu
          className="side-nav-menu"
          anchor={libraryMenu.anchor}
          align="start"
          point={libraryMenu.point}
          onClose={closeLibraryMenu}
          label={libraryMenu.label}
        >
          <MenuItem
            danger
            disabled={activeClearState.busy || activeClearState.count === 0}
            onSelect={() => {
              const current = libraryMenu;
              const count = activeClearState.count;
              closeLibraryMenu();
              if (!count) return;
              setConfirmTarget({ page: current.page, anchor: current.anchor, count });
            }}
          >
            {clearMenuLabel(libraryMenu.page)}
          </MenuItem>
        </Menu>
      )}
      {confirmTarget && dialog && (
        <ConfirmDialog
          title={dialog.title}
          body={dialog.body}
          confirmLabel={dialog.confirmLabel}
          busy={confirming || activeClearState.busy}
          onCancel={cancelClear}
          onConfirm={() => void confirmClear()}
        />
      )}
    </nav>
  );
}

function NavIcon({ page }: { page: NavPage }) {
  const Icon = page === "history" ? GalleryVerticalEnd : page === "trash" ? Trash2 : page === "capture" ? Scan : Keyboard;
  return <Icon aria-hidden="true" />;
}

function LiteActions() {
  const { notify, recording } = useApp();
  const { t } = useI18n();
  const startedAt = recording.phase === "recording" ? recording.startedAt : null;
  const failed = (error: unknown) => notify(errorText(error), "error");
  return (
    <div className="nav-group">
      <button className="nav-item quick-action" type="button" onClick={() => void runAction("palette").catch(failed)}>
        <PanelsTopLeft aria-hidden="true" />
        {t("快速操作")}
      </button>
      {startedAt !== null && (
        <button className="nav-item stop-recording" type="button" onClick={() => void stopCurrentRecording(startedAt).then((status) => {
          if (status.phase === "idle" && status.message) notify(status.message);
        }).catch(failed)}>
          <Square aria-hidden="true" fill="currentColor" />
          <span className="nav-label">{t("停止录制 · {target}", { target: recording.target ?? t("窗口") })}</span>
        </button>
      )}
    </div>
  );
}

function Companions({ closeLibraryMenu }: { closeLibraryMenu: () => void }) {
  const { page, navigate, settings, viewedPetId, onSaved, notify } = useApp();
  const { t } = useI18n();
  const { importing, pickFiles } = usePetImport();
  const pets = useMemo(() => sortedPets(settings.petAssets), [settings.petAssets]);
  const viewing = viewedPetId ?? settings.selectedAppearanceId;
  const switching = useRef(false);

  async function switchPet(id: string, unavailable: boolean) {
    if (unavailable || switching.current || (settings.selectedAppearanceId === id && !settings.petHidden)) return;
    switching.current = true;
    try {
      onSaved(await selectPetAppearance(id));
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      switching.current = false;
    }
  }

  const petRow = (asset: PetAsset | null) => {
    const id = asset?.id ?? "app-icon";
    const name = asset ? asset.name : t("应用图标");
    const current = page === "pet" && viewing === id;
    const onDesk = settings.selectedAppearanceId === id && !settings.petHidden;
    const broken = Boolean(asset?.missing);
    return (
      <div
        key={id}
        data-pet-id={id}
        className={`nav-item nav-pet ${current ? "is-on" : ""} ${broken ? "is-broken" : ""}`}
      >
        <button
          type="button"
          className="nav-pet-main"
          aria-current={current ? "page" : undefined}
          aria-pressed={onDesk}
          aria-description={broken ? t("原文件丢了") : t("双击切换桌面伴侣，或按 Enter / 空格")}
          title={`${name} — ${broken ? t("原文件丢了") : t("双击切换桌面伴侣，或按 Enter / 空格")}`}
          onClick={(event) => {
            closeLibraryMenu();
            navigate("pet", { petId: id });
            if (event.detail === 0) void switchPet(id, broken);
          }}
          onDoubleClick={() => void switchPet(id, broken)}
        >
          <span className="nav-label">{name}</span>
        </button>
      </div>
    );
  };

  return (
    <div className="nav-group" role="group" aria-label={t("桌面伴侣")}>
      <h2 className="nav-heading">
        {t("桌面伴侣")}
        <button type="button" className="nav-add" aria-label={t("导入伴侣素材…")} title={t("导入伴侣素材…")} disabled={importing} onClick={() => void pickFiles()}>
          <Plus aria-hidden="true" />
        </button>
      </h2>
      {petRow(null)}
      {pets.map(petRow)}
    </div>
  );
}
