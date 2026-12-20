import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { useI18n } from "../lib/i18n";

/** 默认用于确认不可撤销的操作。需要保留另一种保存方式时，取消仍然只关闭对话框。 */
export function ConfirmDialog({
  title,
  body,
  confirmLabel,
  busy = false,
  onConfirm,
  onCancel,
  alternative,
  leaving = false,
}: {
  title: string;
  body: string;
  confirmLabel: string;
  busy?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
  alternative?: { label: string; onClick: () => void };
  leaving?: boolean;
}) {
  const confirmRef = useRef<HTMLButtonElement>(null);
  const { t } = useI18n();
  useEffect(() => {
    confirmRef.current?.focus();
  }, []);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        if (!busy) onCancel();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [busy, onCancel]);

  return createPortal(
    <div className={`dialog-backdrop ${leaving ? "is-leaving" : ""}`} onClick={() => !busy && onCancel()}>
      <div
        className="dialog"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="confirm-title"
        aria-describedby="confirm-body"
        onClick={(event) => event.stopPropagation()}
      >
        <h2 id="confirm-title" className="dialog-title">{title}</h2>
        <p id="confirm-body" className="dialog-body">{body}</p>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={onCancel} disabled={busy}>{t("取消")}</button>
          {alternative && <button type="button" className="btn" onClick={alternative.onClick} disabled={busy}>{alternative.label}</button>}
          <button ref={confirmRef} type="button" className={alternative ? "btn btn-primary" : "btn btn-danger"} onClick={onConfirm} disabled={busy}>
            {busy ? t("正在删除…") : confirmLabel}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
