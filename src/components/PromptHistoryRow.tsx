import { memo } from "react";
import { formatClock } from "../lib/format";
import { stagger } from "../lib/motion";
import { useI18n } from "../lib/i18n";
import type { PromptHistoryEntry } from "../types";

/** 统一历史流里的一条 Prompt：摘要保留两条预览，展开后显示完整原文与结果。 */
export const PromptHistoryRow = memo(function PromptHistoryRow({
  record,
  index,
  onRemove,
}: {
  onRemove?: (id: string) => void;
  record: PromptHistoryEntry;
  index: number;
}) {
  const { t } = useI18n();
  const isStatic = index >= 12;
  return (
    <details className={`prompt-entry history-prompt-item${isStatic ? " is-static" : ""}`} style={isStatic ? undefined : stagger(index)}>
      <summary className="prompt-summary">
        <time className="mono small quiet">{formatClock(record.createdAt)}</time>
        <span className="prompt-preview">
          <span className="prompt-preview-line">
            <span className="prompt-preview-label">{t("原文")}</span>
            <span className="prompt-preview-text" title={record.original}>{record.original}</span>
          </span>
          <span className="prompt-preview-line">
            <span className="prompt-preview-label">{t("润色")}</span>
            <span className="prompt-preview-text" title={record.polished}>{record.polished}</span>
          </span>
        </span>
        <span className="prompt-rule small quiet">{t(record.template)}</span>
      </summary>
      <div className="prompt-body">
        <section className="prompt-text">
          <h4>{t("原文")}</h4>
          <pre>{record.original}</pre>
        </section>
        <section className="prompt-text">
          <h4>{t("润色文")}</h4>
          <pre>{record.polished}</pre>
        </section>
        {onRemove && <button type="button" className="link danger" onClick={() => onRemove(record.id)}>{t("删除这条记录")}</button>}
      </div>
    </details>
  );
});
