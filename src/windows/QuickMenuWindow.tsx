import "../styles.css";
import "../styles/quick-menu.css";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  authorizeScreenCapture,
  copyText,
  getRecordingStatus, overlayStatus, onOverlaysChanged, type OverlayStatus,
  getShortcutConflicts,
  hideQuickMenu,
  loadSettings,
  onPaletteOpened,
  type PaletteMode,
  onSettingsChanged,
  polishText,
  platformCapabilities,
  readClipboardText,
  resizeQuickMenu,
  runAction,
  showPromptLibrary,
  startRecording, stopCurrentRecording, onRecordingChanged,
} from "../lib/backend";
import { cachedWindows, confirmWindow, ensureFreshWindows, isScreenCapturePermissionError, prefetchWindows, refreshWindows } from "../lib/windowList";
import { formatDuration } from "../lib/format";
import { localizeMessage, useI18n, useWindowTitle } from "../lib/i18n";
import { readAutoCopy } from "../lib/prefs";
import { WindowIdentity } from "../components/WindowIdentity";
import { Keys } from "../components/ui/Keys";
import type { CapturableWindow, RecordingStatus, Settings, ShortcutAction, PlatformCapabilities } from "../types";
import { actionAvailable } from "../lib/capabilities";

type View = "menu" | "windows" | "polish";
type Status = { kind: "busy" | "ok" | "error"; text: string };
type Item = { id: "capture" | "region" | "markup" | "pins" | "unlock-pins" | "fullscreen" | "scrolling" | "record" | "prompts" | "polish"; label: ReactNode; hint?: ReactNode; run: () => void };

/** 成功类提示停留多久后自动收起 */
const OK_HIDE_DELAY_MS = 900;
/** 面板四周的透明边，与 .palette-root 的 padding 一致，给描边与轻阴影留余量 */
const EDGE = 12;
/** 各视图按自身信息密度定宽；高度按内容包裹，切换时只更新一次原生窗口尺寸 */
const PANEL_WIDTH: Record<View, number> = { menu: 220, windows: 280, polish: 420 };

const errorText = (error: unknown) => localizeMessage(
  typeof error === "object" && error !== null && "message" in error ? String(error.message) : String(error),
);

/**
 * 快捷菜单：右键桌宠或按「呼出快捷菜单」快捷键出来。
 * 能做的事列成几行。
 * 键盘就能走完：↑ ↓ 选、↵ 执行、Esc 返回或关掉；润色时 Tab 换规则、Ctrl R 再来一次、Ctrl ← 看原文。
 */
export function QuickMenuWindow() {
  const { t } = useI18n();
  useWindowTitle(t("快速操作"));
  const [settings, setSettings] = useState<Settings | null>(null);
  const [caps, setCaps] = useState<PlatformCapabilities | null>(null);
  const [view, setView] = useState<View>("menu");
  const [directPicker, setDirectPicker] = useState(false);
  const [cursor, setCursor] = useState(0);
  const [pickerMode, setPickerMode] = useState<PaletteMode>("capture");
  const [windows, setWindows] = useState<CapturableWindow[] | null>(null);
  const [capturePermissionRequired, setCapturePermissionRequired] = useState(false);
  const [pickerLoading, setPickerLoading] = useState(false);
  const [overlays, setOverlays] = useState<OverlayStatus>();
  const [recording, setRecording] = useState<RecordingStatus>({ phase: "idle", target: null, startedAt: null });
  const [conflicts, setConflicts] = useState<string[]>([]);
  const [notice, setStatus] = useState<Status | null>(null);
  const transitionLabel = recording.phase === "starting" ? t("正在启动录屏…")
    : recording.phase === "saving" ? t("正在停止并保存录像…") : null;
  const status: Status | null = view === "windows" && pickerMode === "record" && transitionLabel
    ? { kind: "busy", text: transitionLabel }
    : notice;
  const [opening, setOpening] = useState(0);
  const [visible, setVisible] = useState(false);
  const [now, setNow] = useState(() => Date.now());

  // 润色
  const [source, setSource] = useState("");
  const [result, setResult] = useState<string | null>(null);
  const [polishError, setPolishError] = useState<string | null>(null);
  const [running, setRunning] = useState(false);
  const [peek, setPeek] = useState(false);
  const [templateId, setTemplateId] = useState<string | null>(null);
  const runToken = useRef(0);

  const rootRef = useRef<HTMLDivElement>(null);
  const resultRef = useRef<HTMLDivElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const windowListRef = useRef<HTMLDivElement>(null);
  const hideTimer = useRef<number | null>(null);
  const pickerToken = useRef(0);
  const openPickerRef = useRef<(mode: "capture" | "record", force?: boolean) => Promise<void>>(async () => {});
  const lastQuickMenuSize = useRef<{ width: number; height: number } | null>(null);

  const recordingRevision = useRef(0);
  const latestRecording = useRef(recording);
  const recordingRequest = useRef(false);
  const applyRecording = useCallback((next: RecordingStatus) => {
    ++recordingRevision.current;
    latestRecording.current = next;
    setRecording(next);
  }, []);
  const overlayRevision = useRef(0);
  const refresh = useCallback(() => {
    const pinRev = ++overlayRevision.current;
    overlayStatus().then((value) => value && pinRev === overlayRevision.current && setOverlays(value)).catch(() => {});
    loadSettings().then(setSettings).catch(() => {});
    platformCapabilities().then((value) => setCaps(value ?? null)).catch(() => {});
    const revision = ++recordingRevision.current;
    getRecordingStatus().then((value) => value && revision === recordingRevision.current && applyRecording(value)).catch(() => {});
    getShortcutConflicts()
      .then((list) => setConflicts(Array.isArray(list) ? list : []))
      .catch(() => {});
  }, [applyRecording]);

  const reset = useCallback((initialView: View = "menu", direct = false) => {
    if (hideTimer.current !== null) window.clearTimeout(hideTimer.current);
    runToken.current += 1;
    setView(initialView);
    setDirectPicker(direct);
    setCursor(0);
    setStatus(null);
    setWindows(null);
    setCapturePermissionRequired(false);
    setPickerLoading(false);
    setResult(null);
    setPolishError(null);
    setRunning(false);
    setPeek(false);
    lastQuickMenuSize.current = null;
    setOpening((value) => value + 1);
    pickerToken.current += 1;
    window.setTimeout(() => rootRef.current?.focus(), 0);
  }, []);

  useEffect(() => {
    refresh();
    const opened = onPaletteOpened((mode) => {
      setNow(Date.now());
      setVisible(true);
      if (mode === "region" || mode === "fullscreen") {
        reset("windows", true);
        setPickerMode(mode);
        setWindows([]);
        setCapturePermissionRequired(true);
        return;
      }
      if (mode === "capture" || mode === "record") {
        reset("windows", true);
        refresh();
        void openPickerRef.current(mode);
        return;
      }
      reset("menu", false);
      refresh();
      // 菜单一出来就提前读窗口列表，选「快照」「录制」时多半已经读好了
      prefetchWindows();
    });
    const recordingListener = onRecordingChanged(applyRecording);
    const overlaysListener = onOverlaysChanged((next) => { ++overlayRevision.current; setOverlays(next); });
    const settingsListener = onSettingsChanged(setSettings);
    const focus = getCurrentWindow().onFocusChanged(({ payload }) => {
      setVisible(payload);
      if (!payload) void hideQuickMenu();
    });
    return () => {
      void opened.then((unlisten) => unlisten()).catch(() => {});
      void recordingListener.then((off) => off()).catch(() => {});
      void overlaysListener.then((off) => off()).catch(() => {});
      void settingsListener.then((unlisten) => unlisten()).catch(() => {});
      void focus.then((unlisten) => unlisten()).catch(() => {});
      // 自动收起那次 hideQuickMenu 还挂在计时器上。不撤掉的话，窗口已经关了它才触发，
      // 对着已经卸掉的 WebView 发调用（测试里表现为卸载后的 unhandled rejection）。
      if (hideTimer.current !== null) {
        window.clearTimeout(hideTimer.current);
        hideTimer.current = null;
      }
    };
  }, [refresh, reset, applyRecording]);

  useEffect(() => {
    if (!visible || (recording.phase !== "recording" && !running)) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [recording.phase, running, visible]);

  // 窗口大小跟着面板走：换视图时变宽变窄，进润色、展开窗口列表时变高。
  // 每次打开都会重新挂一个面板（key={opening}），要改量新的那个；旧面板移出页面时量到的是 0，不能拿来缩窗口。
  // 用 offsetWidth / offsetHeight：getBoundingClientRect 会把入场动画的 scale(0.97) 算进去，量小一圈。
  useLayoutEffect(() => {
    const panel = panelRef.current;
    if (!panel) return;
    const apply = () => {
      if (!panel.isConnected || panel.offsetHeight === 0) return;
      const width = panel.offsetWidth + EDGE * 2;
      const height = panel.offsetHeight + EDGE * 2;
      const previous = lastQuickMenuSize.current;
      if (previous?.width === width && previous.height === height) return;
      lastQuickMenuSize.current = { width, height };
      void resizeQuickMenu(width, height).catch(() => {
        if (lastQuickMenuSize.current?.width === width && lastQuickMenuSize.current.height === height) {
          lastQuickMenuSize.current = null;
        }
      });
    };
    apply();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(apply);
    observer.observe(panel);
    return () => observer.disconnect();
    // 视图或能力变化会改变行数，当场重量一次，不等 ResizeObserver。
  }, [opening, view, caps, recording.phase, overlays?.pinned, overlays?.locked?.length]);

  function showStatus(next: Status | null, hideAfter = false) {
    if (hideTimer.current !== null) window.clearTimeout(hideTimer.current);
    setStatus(next);
    if (hideAfter) hideTimer.current = window.setTimeout(() => void hideQuickMenu(), OK_HIDE_DELAY_MS);
  }

  const accelerator = (action: ShortcutAction) =>
    settings?.shortcuts.find((item) => item.action === action)?.accelerator ?? null;
  const shortcutHint = (action: ShortcutAction) => {
    if (settings?.shortcutsPaused) return null;
    const value = accelerator(action);
    if (!value) return null;
    if (conflicts.includes(value)) return <span className="signal small">{t("快捷键被占用")}</span>;
    return <Keys value={value} quiet />;
  };

  /** `force`：用户点了「重新读取」或刚授权完，不用缓存。 */
  async function openPicker(mode: "capture" | "record", force = false) {
    const token = ++pickerToken.current;
    setPickerMode(mode);
    setCursor(0);
    showStatus(null);
    // 有上一次的列表就立刻切过去，后台重读完再就地换成新的
    const stale = force ? null : cachedWindows();
    if (stale !== null) {
      setWindows(stale);
      setCapturePermissionRequired(false);
      setView("windows");
    } else {
      setPickerLoading(true);
    }
    try {
      const list = await (force ? refreshWindows() : ensureFreshWindows());
      if (token !== pickerToken.current) return;
      // 没有旧列表时等列表到手再切页：避免「读取中」矮面板和完整列表之间再改一次高度。
      setWindows(list);
      setCursor((value) => Math.min(value, Math.max(list.length - 1, 0)));
      setCapturePermissionRequired(false);
      setView("windows");
    } catch (error) {
      if (token !== pickerToken.current) return;
      const permissionRequired = isScreenCapturePermissionError(error);
      // 后台重读失败但旧列表还在：继续用它，选中时会再确认窗口是否还在
      if (stale !== null && !permissionRequired) return;
      setWindows([]);
      setView("windows");
      setCapturePermissionRequired(permissionRequired);
      if (!permissionRequired) showStatus({ kind: "error", text: t(errorText(error)) });
    } finally {
      if (token === pickerToken.current) setPickerLoading(false);
    }
    rootRef.current?.focus();
  }
  openPickerRef.current = openPicker;

  const pickerTitle = pickerMode === "region" ? t("区域截图")
    : pickerMode === "fullscreen" ? t("全屏截图")
    : t(pickerMode === "capture" ? "选择要截取的窗口" : "选择要录制的窗口");

  async function retryCapture() {
    if (pickerMode === "region" || pickerMode === "fullscreen") {
      await runAction(pickerMode).catch((error) => showStatus({ kind: "error", text: errorText(error) }));
    } else {
      await openPicker(pickerMode, true);
    }
  }

  async function authorizeCapture() {
    const token = ++pickerToken.current;
    setPickerLoading(true);
    showStatus(null);
    rootRef.current?.focus();
    try {
      const granted = await authorizeScreenCapture();
      if (token !== pickerToken.current) return;
      if (granted) await retryCapture();
    } catch (error) {
      if (token === pickerToken.current) showStatus({ kind: "error", text: t(errorText(error)) });
    } finally {
      if (token === pickerToken.current) setPickerLoading(false);
    }
  }

  function leavePicker() {
    pickerToken.current += 1;
    setPickerLoading(false);
    if (directPicker) {
      void hideQuickMenu();
      return;
    }
    setView("menu");
    rootRef.current?.focus();
  }

  async function openPromptLibrary() {
    try {
      await showPromptLibrary();
    } catch (error) {
      showStatus({ kind: "error", text: t(errorText(error)) });
    }
  }

  async function pickWindow(choice: CapturableWindow) {
    // 列表可能是旧的：有重读在路上就等它，确认窗口还在再动手；没有重读时同步判断，不多等。
    const pending = confirmWindow(choice);
    const item = pending instanceof Promise ? await pending : pending;
    if (!item) {
      showStatus({ kind: "error", text: t("这个窗口已经关闭，请重新选择") });
      const token = pickerToken.current;
      void refreshWindows()
        .then((list) => {
          if (token === pickerToken.current) setWindows(list);
        })
        .catch(() => {});
      return;
    }
    if (pickerMode === "capture") {
      // 后端先把快捷菜单藏起来再截，免得截进画面；失败会记进活动，主窗口的猫会说
      void runAction("capture", item.id).catch(() => {});
      return;
    }
    await changeRecording("start", item);
  }

  async function changeRecording(action: "start" | "stop", item?: CapturableWindow) {
    const current = latestRecording.current;
    const stop = action === "stop";
    if (recordingRequest.current || current.phase !== (stop ? "recording" : "idle")) return;
    if (stop && (current.startedAt == null || current.startedAt !== recording.startedAt)) return;
    const revision = ++recordingRevision.current;
    const token = runToken.current;
    recordingRequest.current = true;
    showStatus(null);
    try {
      const next = stop && current.startedAt != null
        ? await stopCurrentRecording(current.startedAt)
        : await startRecording(item?.id);
      if (revision === recordingRevision.current) applyRecording(next);
      const latest = latestRecording.current;
      if (token !== runToken.current || latest.phase !== next.phase || latest.startedAt !== next.startedAt) return;
      if (stop) {
        if (next.phase === "idle") void hideQuickMenu();
        else if (next.phase === "recording") showStatus({ kind: "ok", text: t("录制还在继续") });
        return;
      }
      if (next.phase !== "recording") return;
      if (!directPicker) setView("menu");
      const message = next.message?.trim();
      showStatus({
        kind: "ok",
        text: message ? localizeMessage(message) : t("开始录制 {target}", { target: next.target ?? item?.appName ?? t("录制") }),
      }, true);
    } catch (error) {
      if (token === runToken.current) showStatus({ kind: "error", text: t(errorText(error)) });
    } finally {
      recordingRequest.current = false;
    }
  }

  const run = useCallback(
    async (text: string, template: string | null) => {
      const token = ++runToken.current;
      setRunning(true);
      setPolishError(null);
      setResult(null);
      setPeek(false);
      try {
        const polished = await polishText(text, template);
        if (token !== runToken.current) return;
        setResult(polished);
        if (readAutoCopy()) {
          void copyText(polished).catch((error) => {
            if (token === runToken.current) {
              setPolishError(t("自动复制失败：{detail}", { detail: errorText(error) }));
            }
          });
        }
      } catch (error) {
        if (token !== runToken.current) return;
        setPolishError(t(errorText(error)));
      } finally {
        if (token === runToken.current) setRunning(false);
      }
    },
    [t],
  );

  function enterPolish(text: string) {
    const trimmed = text.trim();
    if (!trimmed) return;
    const template = settings?.activeTemplateId ?? null;
    setSource(trimmed);
    setResult(null);
    setTemplateId(template);
    setView("polish");
    showStatus(null);
    if (!settings?.baseUrl || !settings?.model) {
      setPolishError(t("请先在 Prompt 页的设置中填写模型接口。"));
      return;
    }
    void run(trimmed, template);
  }

  async function polishClipboardText() {
    try {
      enterPolish(await readClipboardText());
    } catch (error) {
      showStatus({ kind: "error", text: t(errorText(error)) });
    }
  }

  function cycleRule(step: number) {
    const templates = settings?.templates ?? [];
    if (templates.length < 2) return;
    const index = Math.max(0, templates.findIndex((item) => item.id === templateId));
    const next = templates[(index + step + templates.length) % templates.length];
    setTemplateId(next.id);
    if (settings?.baseUrl && settings.model) void run(source, next.id);
  }

  async function copyAndClose() {
    if (!result) return;
    try {
      await copyText(result);
      void hideQuickMenu();
    } catch (error) {
      showStatus({ kind: "error", text: t(errorText(error)) });
    }
  }

  const usesWaylandPortal = caps?.os === "linux" && caps.displayServer.startsWith("Wayland");

  const items = useMemo<Item[]>(() => {
    const list: Item[] = [
      {
        id: "capture",
        label: t("窗口截图"),
        hint: shortcutHint("snapshot"),
        run: () => void openPicker("capture"),
      },
      {
        id: "region",
        label: t("区域截图"),
        hint: shortcutHint("region"),
        run: () => void runAction("region").catch((e) => showStatus({ kind: "error", text: errorText(e) })),
      },
      {
        id: "fullscreen",
        label: t("全屏截图"),
        hint: shortcutHint("fullscreen"),
        run: () => void runAction("fullscreen").catch(() => {}),
      },
      {
        id: "scrolling",
        label: t("长截图"),
        hint: shortcutHint("scrolling"),
        run: () => void runAction("scrolling").catch((error) => showStatus({ kind: "error", text: errorText(error) })),
      },
      recording.phase === "recording"
        ? {
            id: "record",
            label: t("停止录制 · {target}", { target: recording.target ?? t("窗口") }),
            // 时长放在右边：窗口名太长时左边会被截掉，时长不能跟着没了
            hint: (
              <>
                <span className="mono signal">{formatDuration(now - (recording.startedAt ?? now))}</span>
                {shortcutHint("record")}
              </>
            ),
            run: () => void changeRecording("stop"),
          }
        : {
            id: "record",
            label: transitionLabel ?? t("录屏"),
            hint: transitionLabel ? null : shortcutHint("record"),
            run: () => {
              if (latestRecording.current.phase !== "idle" || recordingRequest.current) return;
              void (usesWaylandPortal ? changeRecording("start") : openPicker("record"));
            },
          },
      {
        id: "markup",
        label: t("标注最近截图"),
        hint: shortcutHint("markup"),
        run: () => void runAction("markup").catch((e) => showStatus({ kind: "error", text: errorText(e) })),
      },
      {
        id: "unlock-pins",
        label: t("解锁全部贴图"),
        run: () => void runAction("unlock-pins").catch((e) => showStatus({ kind: "error", text: errorText(e) })),
      },
      {
        id: "pins",
        label: t(overlays?.visible ? "隐藏全部贴图" : "显示全部贴图"),
        hint: shortcutHint("pins"),
        run: () => void runAction("pins").catch((e) => showStatus({kind:"error",text:errorText(e)})),
      },
      {
        id: "prompts",
        label: t("Prompt 库"),
        hint: shortcutHint("prompts"),
        run: () => void openPromptLibrary(),
      },
      {
        id: "polish",
        label: t("润色 Prompt"),
        hint: shortcutHint("polish"),
        run: () => void polishClipboardText(),
      },
    ];
    // An active session always keeps its Stop entry, even if a capability
    // probe fails after recording has already started.
    return list.filter((item) => item.id === "unlock-pins" ? overlays?.locked?.length :
      item.id === "pins" ? overlays?.pinned :
      item.id === "capture" ||
      (item.id === "record" && recording.phase !== "idle") || actionAvailable(item.id, caps));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings, caps, recording, conflicts, now, t, overlays]);

  const visibleWindows = windows ?? [];

  // 进润色后键盘焦点落在结果区，Tab / ↵ / Esc 才接得住
  useEffect(() => {
    if (view === "polish") resultRef.current?.focus();
    else rootRef.current?.focus();
  }, [opening, view]);

  const rowCount = view === "menu" ? items.length : view === "windows" ? visibleWindows.length : 0;
  useEffect(() => setCursor(0), [view]);
  useEffect(() => {
    if (view === "menu") setCursor((value) => Math.min(value, items.length - 1));
  }, [view, items.length]);

  // 键盘越过第 5 个窗口时，让当前选中项始终留在 5 行的可视区域内。
  useEffect(() => {
    if (view !== "windows") return;
    windowListRef.current
      ?.querySelector<HTMLElement>('[role="option"][aria-selected="true"]')
      ?.scrollIntoView?.({ block: "nearest" });
  }, [cursor, view, windows]);

  function nextCursor(value: number, direction: number) {
    if (!rowCount) return 0;
    return (value + direction + rowCount) % rowCount;
  }

  function onKeyDown(event: React.KeyboardEvent) {
    if (view === "polish") {
      if (event.key === "Escape") {
        event.preventDefault();
        runToken.current += 1;
        setRunning(false);
        setView("menu");
        window.setTimeout(() => rootRef.current?.focus(), 0);
      } else if (event.key === "Tab") {
        event.preventDefault();
        cycleRule(event.shiftKey ? -1 : 1);
      } else if (event.key === "Enter" && !event.shiftKey) {
        event.preventDefault();
        if (!running) void copyAndClose();
      } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "r") {
        event.preventDefault();
        if (!running) void run(source, templateId);
      } else if ((event.ctrlKey || event.metaKey) && event.key === "ArrowLeft") {
        event.preventDefault();
        setPeek((value) => !value);
      }
      return;
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setCursor((value) => nextCursor(value, 1));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setCursor((value) => nextCursor(value, -1));
    } else if (event.key === "Enter") {
      // 授权页的按钮保留浏览器默认键盘激活，不能被窗口列表的回车处理吞掉。
      if (event.target instanceof HTMLButtonElement) return;
      event.preventDefault();
      if (view === "menu") items[cursor]?.run();
      else if (visibleWindows[cursor]) void pickWindow(visibleWindows[cursor]);
    } else if (event.key === "Escape") {
      event.preventDefault();
      if (view === "windows") {
        leavePicker();
      } else void hideQuickMenu();
    }
  }

  const templates = settings?.templates ?? [];
  const templateName = t(templates.find((item) => item.id === templateId)?.name ?? "默认规则");

  return (
    <div
      ref={rootRef}
      tabIndex={-1}
      className="palette-root"
      onMouseDown={(event) => {
        // 点在面板外面（透明区域）就收起
        if (event.target === event.currentTarget) void hideQuickMenu();
      }}
      onKeyDown={onKeyDown}
    >
      <div className="palette-wrap" key={opening} style={{ width: PANEL_WIDTH[view] }}>
        <div className="palette" ref={panelRef} role="dialog" aria-label={t("应用快照快捷菜单")}>
          {view === "polish" ? (
            <div className="palette-polish">
              <div className="palette-source small">
                <span className="quiet">{t("原文")}</span>
                <span className="palette-source-text">{source}</span>

              </div>
              <div className="palette-result" tabIndex={-1} ref={resultRef} aria-live="polite">
                {running ? (
                  <p className="palette-busy">
                    <span className="busy-line" aria-hidden="true" />
                    <span>
                      {t("正在按「{template}」润色…", {
                        template: templateName,
                      })}
                    </span>
                  </p>
                ) : polishError ? (
                  <p className="signal">
                    {polishError}　{settings?.baseUrl && settings.model && (
                      <button type="button" className="link" onClick={() => void run(source, templateId)}>{t("重试")}</button>
                    )}
                  </p>
                ) : (
                  <p className="palette-result-text">{peek ? source : result}</p>
                )}
              </div>
              <div className="palette-foot small">
                <button type="button" className="text-btn palette-rule" onClick={() => cycleRule(1)} disabled={templates.length < 2}>
                  <span className="strong">{templateName}</span>
                </button>
                <span className="spacer" />
                <button type="button" className="text-btn ink-2" onClick={() => setPeek((value) => !value)} disabled={!result}>
                  {peek ? t("看结果") : t("看原文")}<span className="mono quiet">Ctrl ←</span>
                </button>
                <button type="button" className="text-btn ink-2" onClick={() => void run(source, templateId)} disabled={running}>
                  {t("再来一次")}<span className="mono quiet">Ctrl R</span>
                </button>
                <button type="button" className="btn btn-primary" onClick={() => void copyAndClose()} disabled={!result || running}>
                  {t("复制并关闭")}<span className="mono">↵</span>
                </button>
              </div>
            </div>
          ) : (
            <>
              {view === "windows" && (
                <div className="palette-window-head">
                  {!directPicker && (
                    <button type="button" className="palette-back" aria-label={t("返回")} onClick={leavePicker}>
                      <svg width="7" height="12" viewBox="0 0 7 12" aria-hidden="true"><path d="M6 1L1 6l5 5" fill="none" stroke="currentColor" strokeWidth="1.4" /></svg>
                    </button>
                  )}
                  <span className="palette-window-heading">
                    {pickerTitle}
                  </span>
                  <span className="mono small quiet">Esc</span>
                </div>
              )}

              {view === "menu" ? (
                <div className="palette-list palette-menu" role="listbox" aria-label={t("动作")}>
                  {items.map((item, index) => (
                    <button
                      key={item.id}
                      type="button"
                      role="option"
                      aria-selected={index === cursor}
                      aria-disabled={item.id === "record" && transitionLabel ? true : undefined}
                      className={`palette-item ${index === cursor ? "is-on" : ""}`}
                      onMouseMove={() => setCursor(index)}
                      onClick={item.run}
                    >
                      <span className="palette-label">{item.label}</span>
                      {item.hint && <span className="palette-hint">{item.hint}</span>}
                    </button>
                  ))}
                </div>
              ) : (
                <div ref={windowListRef} className={`palette-list palette-windows${capturePermissionRequired ? " is-permission" : ""}`} role={capturePermissionRequired ? "group" : "listbox"} aria-label={pickerTitle}>
                  {windows === null && <p className="palette-empty small quiet">{t("正在读取窗口…")}</p>}
                  {capturePermissionRequired && (
                    <div className="palette-permission">
                      <p className="small" role="alert">{t("需要「屏幕录制」权限才能读取和截取窗口")}</p>
                      <details className="permission-help small ink-2">
                        <summary>{t("授权帮助")}</summary>
                        <p>{t("请在系统设置 → 隐私与安全性 → 屏幕录制中允许应用快照，然后重新读取。若已开启仍无法读取，请退出并重新打开应用。")}</p>
                        <p>{t("若更新后已开启权限并重启仍提示授权，请在屏幕录制设置中移除旧的应用快照，再添加「应用程序」中的 snapshot.app 并开启权限。")}</p>
                      </details>
                      <div className="palette-permission-actions">
                        <button type="button" className="btn btn-small" disabled={pickerLoading} onClick={() => void authorizeCapture()}>{t("打开系统设置")}</button>
                        <button type="button" className="text-btn small" disabled={pickerLoading} onClick={() => void retryCapture()}>{t("重新读取")}</button>
                      </div>
                    </div>
                  )}
                  {windows !== null && visibleWindows.length === 0 && !capturePermissionRequired && status?.kind !== "error" && (
                    <p className="palette-empty small quiet">{t("没有找到可用的窗口")}</p>
                  )}
                  {visibleWindows.map((item, index) => {
                    return <button
                      key={item.id}
                      type="button"
                      role="option"
                      aria-selected={index === cursor}
                      aria-disabled={pickerMode === "record" && recording.phase !== "idle" ? true : undefined}
                      className={`palette-item ${index === cursor ? "is-on" : ""}`}
                      onMouseMove={() => setCursor(index)}
                      onClick={() => void pickWindow(item)}
                    >
                      <WindowIdentity item={item} variant="palette" />
                    </button>;
                  })}
                </div>
              )}
            </>
          )}
          {status && (
            <div className={`palette-status small is-${status.kind}`} role="status">
              {status.kind === "busy" && <span className="busy-dot" aria-hidden="true" />}
              {status.text}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
