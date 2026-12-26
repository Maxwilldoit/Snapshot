import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";
import { errorText, useApp } from "../app/context";
import { Switch } from "./ui/Switch";
import { listClipboardApps, savePreferences } from "../lib/backend";
import { useI18n } from "../lib/i18n";
import type { ClipboardPrivacy, ExcludedApp } from "../types";

export function ClipboardPrivacyDialog({ value, onClose }: { value: ClipboardPrivacy; onClose: () => void }) {
  const { t } = useI18n();
  const { onSaved } = useApp();
  const [draft, setDraft] = useState(value);
  const [apps, setApps] = useState<ExcludedApp[]>([]);
  const [loadError, setLoadError] = useState("");
  const [saveError, setSaveError] = useState("");
  const [busy, setBusy] = useState(false);
  const dialog = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const previous = document.activeElement;
    dialog.current?.focus();
    let active = true;
    void listClipboardApps().then(
      (list) => { if (active) setApps(list); },
      (error) => { if (active) setLoadError(errorText(error)); },
    );
    return () => {
      active = false;
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus();
    };
  }, []);

  async function save() {
    setBusy(true);
    setSaveError("");
    try {
      onSaved(await savePreferences({ clipboardPrivacy: draft }));
      onClose();
    } catch (error) {
      setSaveError(errorText(error));
      setBusy(false);
    }
  }

  function toggle(key: Exclude<keyof ClipboardPrivacy, "excludedApps">, label: string) {
    return (
      <div className="clip-option">
        <label htmlFor={key}>{label}</label>
        <Switch id={key} label={label} value={draft[key]} disabled={busy}
          onChange={(next) => setDraft({ ...draft, [key]: next })} />
      </div>
    );
  }

  const available = apps.filter(({ id }) => !draft.excludedApps.some((app) => app.id === id));
  return createPortal(
    <div className="dialog-backdrop" onClick={() => !busy && onClose()}>
      <div className="dialog clip-privacy" role="dialog" aria-modal="true" aria-labelledby="clip-privacy-title"
        tabIndex={-1} ref={dialog} onClick={(event) => event.stopPropagation()} onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            if (!busy) onClose();
          }
          if (event.key !== "Tab") return;
          const controls = event.currentTarget.querySelectorAll<HTMLElement>("button:enabled, select:enabled");
          const first = controls[0];
          const last = controls[controls.length - 1];
          if (event.shiftKey ? event.target === first || event.target === dialog.current : event.target === last) {
            event.preventDefault();
            (event.shiftKey ? last : first)?.focus();
          }
        }}>
        <h2 id="clip-privacy-title" className="dialog-title">{t("剪贴板隐私")}</h2>
        {toggle("paused", t("暂停自动记录"))}
        <h3 className="dialog-title">{t("跳过包含以下内容的文字")}</h3>
        {toggle("credentials", t("密码、密钥和访问令牌"))}
        {toggle("codes", t("带提示词的验证码"))}
        {toggle("identifiers", t("银行卡号和中国居民身份证号"))}
        {toggle("contacts", t("中国大陆手机号和邮箱"))}
        <h3 className="dialog-title">{t("排除应用")}</h3>
        <select className="input" value="" disabled={busy || !available.length} aria-label={t("添加运行中的应用")}
          onChange={(event) => {
            const app = available.find(({ id }) => id === event.target.value);
            if (app) setDraft({ ...draft, excludedApps: [...draft.excludedApps, app] });
          }}>
          <option value="" disabled>{t("添加运行中的应用")}</option>
          {available.map(({ id, name }) => <option key={id} value={id} title={id}>{name}</option>)}
        </select>
        {loadError && <p role="alert">{loadError}</p>}
        {draft.excludedApps.map(({ id, name }) => (
          <div key={id} className="clip-option">
            <span title={id}>{name}</span>
            <button type="button" className="tb-btn" disabled={busy} aria-label={t("移除「{name}」", { name })}
              onClick={() => setDraft({ ...draft, excludedApps: draft.excludedApps.filter((app) => app.id !== id) })}>
              <X />
            </button>
          </div>
        ))}
        <p className="dialog-body">{t("识别到来源时跳过该应用的文字和图片。来源可能不准确，处理敏感内容时可暂停记录。")}</p>
        {saveError && <p role="alert">{saveError}</p>}
        <div className="dialog-actions">
          <button type="button" className="btn" disabled={busy} onClick={onClose}>{t("取消")}</button>
          <button type="button" className="btn btn-primary" disabled={busy} onClick={() => void save()}>{t("保存")}</button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
