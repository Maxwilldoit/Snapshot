import { savePreferences } from "../lib/backend";
import { errorText, useApp } from "../app/context";
import type { Settings } from "../types";

// 同一 WebView 内的偏好按用户操作顺序提交；失败不会阻塞后续保存。
let preferenceQueue: Promise<void> = Promise.resolve();

export function usePreferences() {
  const { onSaved, notify } = useApp();
  return async (patch: Partial<Settings>, message?: string) => {
    const request = preferenceQueue.then(() => savePreferences(patch));
    preferenceQueue = request.then(() => undefined, () => undefined);
    try {
      onSaved(await request);
      if (message) notify(message);
    } catch (error) {
      notify(errorText(error), "error");
    }
  };
}
