import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { applyDocumentLanguage, I18nProvider, localizeMessage, translate, useI18n } from "./i18n";
import { englishMessages } from "../i18n/messages";
import { backendErrorEnglish, backendErrorPatterns } from "../i18n/messages/errors";

function LanguageProbe() {
  const { language, t } = useI18n();
  return (
    <div>
      <span data-testid="language">{language}</span>
      <span>{t("设置")}</span>
    </div>
  );
}

describe("interface language", () => {
  it("translates product copy and interpolates dynamic values", () => {
    expect(translate("en", "窗口截图")).toBe("Window Screenshot");
    expect(translate("en", "{count} 个冲突", { count: 3 })).toBe("3 conflicts");
    expect(translate("zh", "{count} 个冲突", { count: 3 })).toBe("3 个冲突");
  });

  it("picks singular or plural English and keeps Chinese untouched", () => {
    expect(translate("en", "{count} 个冲突", { count: 1 })).toBe("1 conflict");
    expect(translate("en", "{count} 字", { count: "1,024" })).toBe("1,024 characters");
    expect(translate("en", "{count} 字", { count: "1" })).toBe("1 character");
    expect(translate("en", "{count} 个冲突", { count: 2 })).toBe("2 conflicts");
    expect(translate("en", "拉到了 {count} 个模型", { count: 1 })).toBe("Found 1 model");
    expect(translate("zh", "{count} 个冲突", { count: 1 })).toBe("1 个冲突");
  });

  it("lowercases an action word inside an English sentence", () => {
    expect(translate("en", "{action}失败：{detail}", { action: translate("en", "保存"), detail: "Disk full." }))
      .toBe("Couldn’t save. Disk full.");
    expect(translate("zh", "{action}失败：{detail}", { action: "保存", detail: "磁盘已满" })).toBe("保存失败：磁盘已满");
  });

  it("keeps the English glossary consistent", () => {
    const copy = [
      ...Object.values(englishMessages),
      ...Object.values(backendErrorEnglish),
      ...backendErrorPatterns.map(([, text]) => text),
    ];
    // 术语表：截图记录 = History，润色 = Enhance，桌宠 = Pet，编号 = Counter（与 CleanShot X、Shottr、Codex、Augment 等的叫法一致）
    const banned = [/\bcompanion/i, /\bpreferences\b/i, /\bannotat/i, /\bsnapshots?\b(?!\.app)/, /successfully/i, /\bplease\b/i, /!/, /failed to /i, /\bcould not\b/i, /\bfullscreen\b/i, /(?<!prompt )\blibrary\b/i, /\brewrit/i, /\bpolish/i, /numbered step/i, /desktop pets?\b/i];
    for (const text of copy) {
      for (const pattern of banned) {
        if (pattern.test(text)) {
          throw new Error(`“${text}” breaks the glossary (${pattern})`);
        }
      }
    }
  });

  it("uses the settled names for the main features", () => {
    expect(translate("en", "资料库")).toBe("History");
    expect(translate("en", "保存")).toBe("Save");
    expect(translate("en", "润色 Prompt")).toBe("Enhance Prompt");
    expect(translate("en", "桌面伴侣")).toBe("Pets");
    expect(translate("en", "素材库")).toBe("Pet Gallery");
    expect(translate("en", "马赛克")).toBe("Pixelate");
  });

  it("translates common native errors, including interpolated details", () => {
    expect(localizeMessage("目标窗口已经关闭", "en")).toBe("That window is closed. Choose another one.");
    expect(localizeMessage("截取失败：permission denied", "en")).toBe("Couldn’t take the screenshot. permission denied");
    expect(localizeMessage("已存入历史记录", "en")).toBe("Saved to History");
    expect(localizeMessage("保存快照失败：disk full", "en")).toBe("Couldn’t save the screenshot. disk full");
    expect(localizeMessage("目标窗口已经关闭", "zh")).toBe("目标窗口已经关闭");
  });

  it("explains background capture errors without requesting Accessibility permission", () => {
    expect(localizeMessage("目标窗口暂无可用画面，若已最小化请先还原后重试", "en"))
      .toBe("That window has nothing to capture right now. If it’s minimized, restore it and try again.");
    expect(localizeMessage("无感窗口采集超时，请检查屏幕录制权限或先还原最小化窗口", "en"))
      .toBe("Capturing the window took too long. Check Screen Recording permission, or restore the window if it’s minimized.");
    expect(localizeMessage("无感窗口采集失败：permission denied", "en"))
      .toBe("Couldn’t capture the window. permission denied");
  });

  it("translates single-line and multiline recording and recovery errors with zero leftover Chinese", () => {
    const published = "/var/recordings/Snapshot-2026-12-16_17-00-00.mp4";
    const raw = "/var/recordings/snapshot-1797000000000-1234-0/recording.mp4";
    const stage = "/var/recordings/snapshot-1797000000000-1234-0";
    const cases: Array<[string, string]> = [
      [
        `已将可恢复的录像加入历史，请检查完整性\n${published}\n屏幕共享已结束`,
        `Recovered to History. Check the recording for missing content.\n${published}\nScreen sharing ended.`,
      ],
      [
        `已将可恢复的录像加入历史，请检查完整性\n${published}\n屏幕共享已结束\n保留的录制原件\n${raw}`,
        `Recovered to History. Check the recording for missing content.\n${published}\nScreen sharing ended.\nRecording source retained at\n${raw}`,
      ],
      [
        `已将可恢复的录像加入历史，请检查完整性\n${published}\n屏幕共享数据流意外中断\n保留的录制原件\n${raw}`,
        `Recovered to History. Check the recording for missing content.\n${published}\nThe screen sharing stream ended unexpectedly.\nRecording source retained at\n${raw}`,
      ],
      [
        `已将可恢复的录像加入历史，请检查完整性\n${published}\n被录制的窗口已关闭`,
        `Recovered to History. Check the recording for missing content.\n${published}\nThe recorded window was closed.`,
      ],
      [
        `已将可恢复的录像加入历史，请检查完整性\n${published}\n被录制的窗口已关闭\n保留的录制原件\n${raw}`,
        `Recovered to History. Check the recording for missing content.\n${published}\nThe recorded window was closed.\nRecording source retained at\n${raw}`,
      ],
      [
        `已将可恢复的录像加入历史，请检查完整性\n${published}\n上次录制意外中断\n保留的录制原件\n${raw}`,
        `Recovered to History. Check the recording for missing content.\n${published}\nThe previous recording was interrupted\nRecording source retained at\n${raw}`,
      ],
      [
        `已将可恢复的录像加入历史，请检查完整性\n${published}\n录像末尾不完整\n保留的录制原件\n${raw}`,
        `Recovered to History. Check the recording for missing content.\n${published}\nIncomplete final fragment\nRecording source retained at\n${raw}`,
      ],
      [
        `已将可恢复的录像加入历史，请检查完整性\n${published}\nffmpeg 收尾失败（signal: 9 (SIGKILL)） \n保留的录制原件\n${raw}`,
        `Recovered to History. Check the recording for missing content.\n${published}\nffmpeg couldn’t finish the recording (signal: 9 (SIGKILL)).\nRecording source retained at\n${raw}`,
      ],
      [
        `已将可恢复的录像加入历史，请检查完整性\n${published}\nffmpeg 收尾失败（exit status: 1） Error writing trailer\nNo space left on device\n保留的录制原件\n${raw}`,
        `Recovered to History. Check the recording for missing content.\n${published}\nffmpeg couldn’t finish the recording (exit status: 1). Error writing trailer\nNo space left on device\nRecording source retained at\n${raw}`,
      ],
      [
        `已将可恢复的录像加入历史，请检查完整性\n${published}\n录制进程意外退出（signal: 15 (SIGTERM)）`,
        `Recovered to History. Check the recording for missing content.\n${published}\nThe recorder exited unexpectedly (signal: 15 (SIGTERM)).`,
      ],
      [
        `原件已保留，暂未能恢复录像\n保留的录制原件\n${raw}\n屏幕共享已结束 (Incomplete MP4)`,
        `The original was retained. Recovery is incomplete.\nRecording source retained at\n${raw}\nScreen sharing ended. (Incomplete MP4)`,
      ],
      [
        `原件已保留，暂未能恢复录像\n保留的录制原件\n${raw}\n被录制的窗口已关闭 (Incomplete MP4)`,
        `The original was retained. Recovery is incomplete.\nRecording source retained at\n${raw}\nThe recorded window was closed. (Incomplete MP4)`,
      ],
      [
        `原件已保留，暂未能恢复录像\n保留的录制原件\n${raw}\n录制文件不完整 (Incomplete MP4)`,
        `The original was retained. Recovery is incomplete.\nRecording source retained at\n${raw}\nIncomplete recording (Incomplete MP4)`,
      ],
      [
        `原件已保留，暂未能恢复录像\n保留的录制原件\n${raw}\n上次录制意外中断 (Input/output error (os error 5))`,
        `The original was retained. Recovery is incomplete.\nRecording source retained at\n${raw}\nThe previous recording was interrupted (Input/output error (os error 5))`,
      ],
      [
        `磁盘空间不足，录制原件已完整保留，释放磁盘空间后重新打开应用即可自动恢复 (No space left on device (os error 28))\n保留的录制原件\n${raw}`,
        `Disk is full. The original recording is preserved intact — free up disk space and reopen Snapshot to recover it automatically. (No space left on device (os error 28))\nRecording source retained at\n${raw}`,
      ],
      [
        `Permission denied (os error 13)\n保留的录制原件\n${raw}`,
        `Permission denied (os error 13)\nRecording source retained at\n${raw}`,
      ],
      [
        `写入屏幕画面失败：Broken pipe (os error 32)\n保留的录制原件\n${raw}`,
        `Couldn’t write the screen capture. Broken pipe (os error 32)\nRecording source retained at\n${raw}`,
      ],
      [
        `录像已保存，未能加入历史\n${published}\nNo space left on device (os error 28)`,
        `Recording saved but not added to History\n${published}\nNo space left on device (os error 28)`,
      ],
      [
        `录像已保存，未能加入历史\n${published}\n无法读取录像历史`,
        `Recording saved but not added to History\n${published}\nCannot read recording history`,
      ],
      [
        `录像仍在写入，将在下次启动时重试\n${raw}`,
        `The recording is still being written. Snapshot will retry on the next launch.\n${raw}`,
      ],
      [
        `录像仍在写入，将在下次启动时重试\n保留的录制原件\n${raw}`,
        `The recording is still being written. Snapshot will retry on the next launch.\nRecording source retained at\n${raw}`,
      ],
      [
        `录制目录不可用：${stage}`,
        `The recording folder is unavailable. ${stage}`,
      ],
      [
        `录制文件不可用：${raw} (No such file or directory (os error 2))`,
        `The recording file can’t be opened. ${raw} (No such file or directory (os error 2))`,
      ],
      [
        "录像路径无效",
        "That recording path is invalid.",
      ],
      [
        "没有收到可保存的视频帧",
        "No video frames were saved",
      ],
      [
        "启动 xdg-desktop-portal ScreenCast 失败：门户拒绝了请求（状态码 2）。请在图形 Wayland 会话中允许屏幕共享，并确认已安装 xdg-desktop-portal 与桌面后端。",
        "Couldn’t start screen sharing (portal rejected the request with code 2). Allow screen sharing in your Wayland session, and make sure xdg-desktop-portal and your desktop’s backend are installed.",
      ],
      [
        "启动 xdg-desktop-portal ScreenCast 失败：门户未返回可用的 PipeWire 视频流节点。请在图形 Wayland 会话中允许屏幕共享，并确认已安装 xdg-desktop-portal 与桌面后端。",
        "Couldn’t start screen sharing (portal returned no PipeWire video stream). Allow screen sharing in your Wayland session, and make sure xdg-desktop-portal and your desktop’s backend are installed.",
      ],
      [
        "写入首帧失败：画面数据不完整",
        "Couldn’t write the first frame. A video frame was incomplete.",
      ],
    ];

    for (const [zh, expectedEn] of cases) {
      const actual = localizeMessage(zh, "en");
      expect(actual).toBe(expectedEn);
      expect(/\p{Script=Han}/u.test(actual)).toBe(false);
      expect(localizeMessage(zh, "zh")).toBe(zh);
    }
  });

  it("follows the Chinese system locale", () => {
    vi.spyOn(navigator, "languages", "get").mockReturnValue(["zh-CN", "zh"]);
    render(<I18nProvider><LanguageProbe /></I18nProvider>);
    expect(screen.getByTestId("language").textContent).toBe("zh");
    expect(screen.getByText("设置")).toBeTruthy();
  });

  it("uses the English system locale on first launch", () => {
    vi.spyOn(navigator, "languages", "get").mockReturnValue(["en-GB", "en"]);
    render(<I18nProvider><LanguageProbe /></I18nProvider>);
    expect(screen.getByTestId("language").textContent).toBe("en");
    expect(screen.getByText("Settings")).toBeTruthy();
    expect(document.documentElement.lang).toBe("en");
  });

  it.each(["zh-TW", "zh-HK", "zh-MO", "zh-Hant", "zh-SG"])("uses Simplified Chinese for %s", (locale) => {
    vi.spyOn(navigator, "languages", "get").mockReturnValue([locale]);
    render(<I18nProvider><LanguageProbe /></I18nProvider>);
    expect(screen.getByTestId("language").textContent).toBe("zh");
    expect(screen.getByText("设置")).toBeTruthy();
  });

  it("sets the document language before the interface renders", () => {
    applyDocumentLanguage("en");
    expect(document.documentElement.lang).toBe("en");
    expect(document.documentElement.dataset.locale).toBe("en");
  });
});
