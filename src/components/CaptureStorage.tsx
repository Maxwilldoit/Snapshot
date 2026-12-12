import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { getRecordingDir, getSnapshotDir, openRecordingsDir, openSnapshotsDir } from "../lib/backend";
import { middleTruncatePath } from "../lib/format";
import { Choices } from "./ui/Choices";
import { Switch } from "./ui/Switch";
import { errorText, useApp } from "../app/context";
import { useI18n } from "../lib/i18n";
import { usePreferences } from "../hooks/usePreferences";

function StoragePathRow({ field }: { field: "saveDir" | "recordingDir" }) {
  const { settings, recording, notify } = useApp();
  const { t } = useI18n();
  const update = usePreferences();
  const snapshot = field === "saveDir";
  const [path, setPath] = useState<string | null>(null);
  const recordingDir = settings.recordingDir.trim();
  const affectsRecording = !snapshot || !recordingDir;
  const locked = affectsRecording && (recording.active || !!recording.transitioning);
  const reason = locked ? t("录像保存完毕后可更改位置") : undefined;

  // 只在本行依赖的目录发生变化时读取实际路径。录制状态变化无需重新请求。
  const explicit = snapshot ? "" : recordingDir;
  const inherited = explicit ? "" : settings.saveDir;
  useEffect(() => {
    let alive = true;
    setPath(null);
    const read = snapshot ? getSnapshotDir : getRecordingDir;
    void read().then((value) => {
      if (alive) setPath(value || "");
    }).catch(() => {
      if (alive) setPath("");
    });
    return () => { alive = false; };
  }, [snapshot, explicit, inherited]);

  async function openFolder() {
    try {
      setPath(await (snapshot ? openSnapshotsDir() : openRecordingsDir()));
    } catch (error) {
      notify(errorText(error), "error");
    }
  }

  async function pickDir() {
    let selected: string | string[] | null;
    try {
      selected = await open({ directory: true, multiple: false });
    } catch {
      notify(t("当前环境不支持选择目录"), "error");
      return;
    }
    if (typeof selected === "string") {
      await update({ [field]: selected }, snapshot ? t("快照保存位置已更改") : t("录像保存位置已更改"));
    }
  }

  const location = path ?? t("正在读取路径");
  const label = location
    ? snapshot ? t("打开快照文件夹：{path}", { path: location }) : t("打开录像文件夹：{path}", { path: location })
    : snapshot ? t("打开快照文件夹") : t("打开录像文件夹");
  return (
    <div className="row storage-path-row">
      <span className="row-label">{snapshot ? t("保存快照到") : t("保存录像到")}</span>
      <span className="row-links">
        <button
          type="button"
          className="storage-path mono small"
          title={path || undefined}
          aria-label={label}
          onClick={() => void openFolder()}
        >
          {path === null ? t("正在读取路径…") : path ? middleTruncatePath(path, 30) : t("打开文件夹")}
        </button>
        <button type="button" className="link" disabled={locked} title={reason} aria-description={reason}
          onClick={() => void pickDir()}>
          {t("更改")}
        </button>
        {settings[field].trim() && (
          <button type="button" className="link" disabled={locked} title={reason} aria-description={reason}
            onClick={() => void update({ [field]: "" }, snapshot ? t("已恢复默认快照位置") : t("已恢复默认录像位置"))}>
            {t("恢复默认")}
          </button>
        )}
      </span>
    </div>
  );
}

/** 截图怎么存：图片格式、存到哪个文件夹。放在「截图与录制」左栏 */
export function SnapshotStorageRows() {
  const { settings, caps } = useApp();
  const { t } = useI18n();
  const update = usePreferences();

  return (
    <>
      <div className="row">
        <span className="row-label">{t("图像格式")}</span>
        <Choices
          ariaLabel={t("图像格式")}
          value={settings.snapshotFormat}
          onChange={(value) => void update({ snapshotFormat: value })}
          options={[
            { value: "png", label: "PNG" },
            { value: "jpeg", label: "JPEG" },
            { value: "webp", label: "WebP" },
          ]}
        />
      </div>
      {(caps?.textRecognition?.available || settings.indexText) && (
        <div className="row">
          <label className="row-label" htmlFor="pref-index-text" title={t("仅在本机识别已有及新增截图，关闭后清除文字索引。")}>
            {t("搜索截图中的文字")}
          </label>
          <Switch id="pref-index-text" label={t("搜索截图中的文字")} value={!!settings.indexText}
            onChange={(indexText) => void update({indexText}, indexText ? t("正在本机建立文字索引") : t("文字索引已清除"))} />
        </div>
      )}
      <StoragePathRow field="saveDir" />
    </>
  );
}

/** 录像存到哪、录不录声音。放在「截图与录制」右栏 */
export function RecordingPanel() {
  const { settings, caps } = useApp();
  const { t } = useI18n();
  const update = usePreferences();
  // Hide unavailable inputs without clearing preferences saved on another system.
  const audioToggles = [
    { key: "recordSystemAudio" as const, label: t("同时录系统声音"), available: !caps || caps.recordingSystemAudio.available },
    { key: "recordMicrophone" as const, label: t("同时录麦克风"), available: !caps || caps.recordingMicrophone.available },
  ].filter((toggle) => toggle.available);

  if (caps && !caps.recording.available) return null;

  return (
    <section className="panel panel-storage">
      <h2 className="panel-title">{t("录制")}</h2>
      <div className="rows">
        <StoragePathRow field="recordingDir" />
        {audioToggles.map((toggle) => (
          <div className="row" key={toggle.key}>
            <label className="row-label" htmlFor={`pref-${toggle.key}`}>{toggle.label}</label>
            <Switch
              id={`pref-${toggle.key}`}
              label={toggle.label}
              value={settings[toggle.key]}
              onChange={(value) => void update({ [toggle.key]: value })}
            />
          </div>
        ))}
      </div>
    </section>
  );
}

