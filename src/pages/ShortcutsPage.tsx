import { LITE } from "../lib/edition";
import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { saveShortcuts, setShortcutCapture } from "../lib/backend";
import { isMacPlatform, normalizeKey, shortcutKeys } from "../lib/format";
import { Keys } from "../components/ui/Keys";
import { errorText, useApp } from "../app/context";
import { Toolbar } from "../app/Shell";
import { useI18n } from "../lib/i18n";
import type { ShortcutAction, ShortcutBinding } from "../types";
import { actionAvailable } from "../lib/capabilities";

const ACTION_LABELS: Record<ShortcutAction, { name: string }> = {
  snapshot: { name: "窗口截图" },
  region: { name: "区域截图" },
  markup: { name: "标注最近截图" },
  pin: { name: "贴出最近截图" },
  pins: { name: "隐藏或显示贴图" },
  scrolling: { name: "长截图" },
  record: { name: "窗口录屏" },
  polish: { name: "润色 Prompt" },
  prompts: { name: "打开 Prompt 库" },
  palette: { name: "呼出快捷菜单" },
};

const GROUPS: Array<{ title: string; actions: ShortcutAction[] }> = [
  { title: "截图与录制", actions: ["record", "snapshot", "region", "scrolling", "markup", "pin", "pins"] },
  { title: LITE ? "快速操作" : "Prompt", actions: ["polish", "prompts", "palette"] },
];

const MODIFIERS = ["Control", "Shift", "Alt", "Meta", "AltGraph", "OS"];
const MODIFIER_CODE = /^(Control|Shift|Alt|Meta)(Left|Right)$/;

function isModifierKey(event: KeyboardEvent | React.KeyboardEvent): boolean {
  return MODIFIERS.includes(event.key) || MODIFIER_CODE.test(event.code);
}

function pressedModifiers(event: KeyboardEvent | React.KeyboardEvent, mac: boolean): string[] {
  const parts: string[] = [];
  if (mac) {
    if (event.ctrlKey) parts.push("Control");
    if (event.altKey) parts.push("Alt");
    if (event.shiftKey) parts.push("Shift");
    if (event.metaKey) parts.push("CommandOrControl");
  } else {
    if (event.ctrlKey) parts.push("CommandOrControl");
    if (event.metaKey) parts.push("Super");
    if (event.altKey) parts.push("Alt");
    if (event.shiftKey) parts.push("Shift");
  }
  return parts;
}

/** 修饰键改变字符，但 event.code 仍是物理键位；用它避免 Shift+2 被记成 @。 */
function shortcutKey(event: KeyboardEvent | React.KeyboardEvent): string {
  const code = event.code;
  if (code && code !== "Unidentified") {
    const digit = /^Digit([0-9])$/.exec(code);
    if (digit) return digit[1];
    const letter = /^Key([A-Z])$/.exec(code);
    if (letter) return letter[1];
    return code;
  }
  return normalizeKey(event.key);
}

function shortcutIdentity(accelerator: string, mac: boolean) {
  return shortcutKeys(accelerator, mac).map((key) => key.toLowerCase()).sort().join("+");
}

/** 改动直接交后端校验、注册和落盘；失败恢复旧绑定。 */
function ShortcutsPanel() {
  const { settings, onSaved, notify, conflicts, setConflicts, caps } = useApp();
  const { t } = useI18n();
  const mac = isMacPlatform(caps?.os);
  const [shortcuts, setShortcuts] = useState(settings.shortcuts);
  const [recording, setRecording] = useState<ShortcutAction | null>(null);
  const [held, setHeld] = useState<string[]>([]);
  const [pendingClear, setPendingClear] = useState<ShortcutAction | null>(null);
  const [rejected, setRejected] = useState<{ action: ShortcutAction; key: string } | null>(null);
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);
  const recordingRef = useRef<ShortcutAction | null>(null);
  const recordingFieldRef = useRef<HTMLButtonElement | null>(null);
  const previousSavedShortcuts = useRef(settings.shortcuts);
  const shortcutsPaused = settings.shortcutsPaused ?? false;

  useEffect(() => {
    const previous = previousSavedShortcuts.current;
    previousSavedShortcuts.current = settings.shortcuts;
    // 暂停开关、托盘会返回整份设置；绑定没变时保留本页尚未保存的编辑。
    if (
      previous.length !== settings.shortcuts.length ||
      settings.shortcuts.some((item, index) =>
        item.action !== previous[index].action || item.accelerator !== previous[index].accelerator,
      )
    ) setShortcuts(settings.shortcuts);
  }, [settings.shortcuts]);

  function startRecording(action: ShortcutAction, field?: HTMLButtonElement | null) {
    recordingRef.current = action;
    if (field) {
      recordingFieldRef.current = field;
      field.focus();
    }
    setRecording(action);
    setPendingClear(null);
    setRejected(null);
  }

  function stopRecording() {
    recordingRef.current = null;
    recordingFieldRef.current = null;
    setRecording(null);
    setHeld([]);
    setPendingClear(null);
  }

  function commitPendingClear(action: ShortcutAction) {
    if (recordingRef.current !== action) return;
    if (pendingClear === action) changeBinding(action, null);
    stopRecording();
  }

  function handleRecordingKeyDown(action: ShortcutAction, event: KeyboardEvent) {
    if (recordingRef.current !== action) return;
    // 放行未带控制修饰键的 Tab / Shift+Tab，让键盘用户能够正常移出焦点触发 onBlur 提交清空或退出录制
    const modifiers = pressedModifiers(event, mac);
    if (event.key === "Tab" && modifiers.every((mod) => mod === "Shift")) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat) return;
    if (event.key === "Escape") {
      stopRecording();
      return;
    }
    if (pendingClear === action && (event.key === "Enter" || event.key === " ")) {
      commitPendingClear(action);
      return;
    }
    if (event.key === "Delete" || event.key === "Backspace") {
      setPendingClear(action);
      setHeld([]);
      setRejected(null);
      return;
    }
    if (isModifierKey(event)) {
      setHeld(modifiers);
      setPendingClear(null);
      return;
    }
    const key = shortcutKey(event);
    if (modifiers.length === 0) {
      // 原先这里是静默 return，用户按了没反应还以为坏了
      setRejected({ action, key });
      setPendingClear(null);
      return;
    }
    acceptShortcut(action, [...modifiers, key].join("+"));
  }

  function acceptShortcut(action: ShortcutAction, accelerator: string) {
    if (recordingRef.current !== action || shortcutsPaused) return;
    changeBinding(action, accelerator);
    setRejected(null);
    stopRecording();
  }

  function handleRecordingKeyUp(action: ShortcutAction, event: KeyboardEvent) {
    if (recording === action && pendingClear !== action) setHeld(pressedModifiers(event, mac));
  }

  const commitRef = useRef(commitPendingClear);
  commitRef.current = commitPendingClear;
  const keyDownRef = useRef(handleRecordingKeyDown);
  keyDownRef.current = handleRecordingKeyDown;
  const keyUpRef = useRef(handleRecordingKeyUp);
  keyUpRef.current = handleRecordingKeyUp;
  const acceptRef = useRef(acceptShortcut);
  acceptRef.current = acceptShortcut;

  useLayoutEffect(() => {
    if (!recording) return;
    if (shortcutsPaused) {
      stopRecording();
      return;
    }
    let active = true;
    void setShortcutCapture((accelerator) => {
      if (active) acceptRef.current(recording, accelerator);
    }).catch((error) => {
      if (!active) return;
      stopRecording();
      notify(errorText(error), "error");
    });
    const onPointerDown = (event: PointerEvent) => {
      const field = recordingFieldRef.current;
      if (field && event.target instanceof Node && field.contains(event.target)) return;
      commitRef.current(recording);
    };
    // macOS WKWebView 点击 <button> 默认不移交键盘焦点；在 window 捕获按键确保录制态一定收得到组合键
    const onKeyDown = (event: KeyboardEvent) => keyDownRef.current(recording, event);
    const onKeyUp = (event: KeyboardEvent) => keyUpRef.current(recording, event);
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("blur", stopRecording);
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keyup", onKeyUp, true);
    return () => {
      active = false;
      void setShortcutCapture(null).catch((error) => notify(errorText(error), "error"));
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("blur", stopRecording);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
    };
  }, [recording, shortcutsPaused, notify]);

  function onRowKeyDown(action: ShortcutAction, event: React.KeyboardEvent<HTMLButtonElement>) {
    if (recording !== action && (event.key === "Enter" || event.key === " ")) {
      event.preventDefault();
      startRecording(action, event.currentTarget);
    }
  }

  async function persist(next: ShortcutBinding[]) {
    if (savingRef.current) return;
    savingRef.current = true;
    const previous = shortcuts;
    setShortcuts(next);
    setSaving(true);
    try {
      const saved = await saveShortcuts(next);
      onSaved(saved);
      setConflicts([]);

    } catch (error) {
      setShortcuts(previous);
      notify(errorText(error), "error");
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  }

  function changeBinding(action: ShortcutAction, accelerator: string | null) {
    if (savingRef.current) return;
    const key = accelerator && shortcutIdentity(accelerator, mac);
    // 两行一次提交，注册或保存失败时一起回退。
    const next = shortcuts.map((item) => {
      if (item.action === action) return { ...item, accelerator };
      if (key && item.accelerator && shortcutIdentity(item.accelerator, mac) === key) {
        return { ...item, accelerator: null };
      }
      return item;
    });
    void persist(next);
  }

  const renderRow = (binding: ShortcutBinding) => {
    const labelName = t(ACTION_LABELS[binding.action].name);
    const isRecording = recording === binding.action;
    const clearing = pendingClear === binding.action;
    const saved = settings.shortcuts.find((item) => item.action === binding.action)?.accelerator ?? null;
    const conflicted = Boolean(binding.accelerator && binding.accelerator === saved && conflicts.includes(binding.accelerator));
    const rejection = rejected?.action === binding.action ? rejected.key : null;
    const locked = saving || shortcutsPaused;
    return (
      <div key={binding.action} className={`row shortcut-row ${isRecording ? "is-recording" : ""}`}>
        <span className="shortcut-text">
          <span className="row-label">{labelName}</span>
          {conflicted && <span className="signal small">{t("没注册上，这组键已被其他程序占用")}</span>}
          {rejection && (
            <span className="signal small">
              {t("只按了 {rejection}。至少要带上 Ctrl、Alt、Shift 中的一个", { rejection })}
            </span>
          )}
        </span>
        <span className="key-field-wrap">
          <button
            type="button"
            ref={(node) => {
              if (isRecording) recordingFieldRef.current = node;
            }}
            className={`key-field ${isRecording ? "is-recording" : ""} ${clearing ? "is-clearing" : ""} ${binding.accelerator && !clearing ? "" : "is-empty"}`}
            aria-label={t("快捷键：{name}，当前按键：{keys}", {
              name: labelName,
              keys: clearing ? t("未设置") : binding.accelerator || t("未设置"),
            })}
            aria-pressed={isRecording}
            disabled={locked}
            onClick={(event) => {
              setRejected(null);
              if (isRecording) {
                commitPendingClear(binding.action);
              } else {
                startRecording(binding.action, event.currentTarget);
              }
            }}
            onKeyDown={(event) => onRowKeyDown(binding.action, event)}
            onBlur={() => {
              if (isRecording) commitPendingClear(binding.action);
            }}
          >
            {clearing ? (
              <>
                <span className="key-field-dot" aria-hidden="true" />
                <span className="key-field-hint" aria-hidden="true">—</span>
              </>
            ) : isRecording && held.length > 0 ? (
              <>
                <Keys value={held.join("+")} mac={mac} className="is-held" />
                <span className="key-field-plus" aria-hidden="true">+ …</span>
              </>
            ) : binding.accelerator ? (
              <>
                {isRecording && <span className="key-field-dot" aria-hidden="true" />}
                <Keys
                  value={binding.accelerator}
                  struck={conflicted}
                  mac={mac}
                  className={isRecording ? "is-ghost" : ""}
                />
              </>
            ) : isRecording ? (
              <>
                <span className="key-field-dot" aria-hidden="true" />
                <span className="key-field-hint">{t("按下快捷键…")}</span>
              </>
            ) : (
              <span className="key-field-hint" aria-hidden="true">—</span>
            )}
          </button>
        </span>
      </div>
    );
  };

  const groups = GROUPS.map((group) => ({
    title: group.title,
    rows: group.actions.filter((action) => actionAvailable(action, caps))
      .flatMap((action) => shortcuts.filter((item) => item.action === action)),
  })).filter((group) => group.rows.length > 0);

  return (
    <div className="shortcuts-panel">
      {shortcutsPaused && (
        <p className="group-note shortcuts-paused-note">
          {t("全局快捷键已暂停，可在菜单栏图标中恢复")}
        </p>
      )}
      {groups.map((group) => (
        <section key={group.title} className={`panel panel-shortcuts ${shortcutsPaused ? "is-off" : ""}`} aria-disabled={shortcutsPaused || undefined}>
          <h2 className="panel-title">{t(group.title)}</h2>
          <div className="rows">{group.rows.map(renderRow)}</div>
        </section>
      ))}
    </div>
  );
}

export function ShortcutsPage() {
  const { t } = useI18n();
  return (
    <div className="mw-page">
      <Toolbar title={t("快捷键")} />
      <div className="mw-scroll pane">
        <div className="form form-narrow">
          <ShortcutsPanel />
        </div>
      </div>
    </div>
  );
}

