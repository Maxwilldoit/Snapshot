import { useCallback, useContext, useEffect, useMemo, useRef, useSyncExternalStore } from "react";
import { AppContext, type Notice, type NoticeKind, type NoticeStore } from "./context";
import { useI18n } from "../lib/i18n";
import { usePresence } from "../lib/motion";

/** 普通提示自己消失，出错的多留一会儿 */
const NOTICE_MS: Record<NoticeKind, number> = { info: 3200, error: 9000 };

/** 主窗口和模态查看器各自管理提示，消息更新只重绘提示本身。 */
export function useNotices() {
  const noticeTimer = useRef<number | null>(null);
  const noticeRef = useRef<Notice | null>(null);
  const noticeListenersRef = useRef<Set<() => void>>(new Set());

  const updateNotice = useCallback((next: Notice | null) => {
    noticeRef.current = next;
    noticeListenersRef.current.forEach((listener) => listener());
  }, []);

  const noticeStore = useMemo<NoticeStore>(
    () => ({
      get: () => noticeRef.current,
      subscribe: (listener) => {
        noticeListenersRef.current.add(listener);
        return () => {
          noticeListenersRef.current.delete(listener);
        };
      },
    }),
    [],
  );

  const notify = useCallback((text: string, kind: NoticeKind = "info") => {
    if (noticeTimer.current !== null) window.clearTimeout(noticeTimer.current);
    const now = Date.now();
    updateNotice({ id: now, text, kind, at: now });
    noticeTimer.current = window.setTimeout(() => updateNotice(null), NOTICE_MS[kind]);
  }, [updateNotice]);

  const dismissNotice = useCallback(() => {
    if (noticeTimer.current !== null) window.clearTimeout(noticeTimer.current);
    updateNotice(null);
  }, [updateNotice]);

  useEffect(() => () => {
    if (noticeTimer.current !== null) window.clearTimeout(noticeTimer.current);
  }, []);

  return { notify, noticeStore, dismissNotice };
}

const emptyNoticeSubscribe = () => () => {};
const getNullNotice = () => null;

/** 一句话提示浮在窗口底部正中：错误提示可以手动关闭 */
export function NoticeLine({ store, onDismiss }: { store?: NoticeStore; onDismiss?: () => void }) {
  const app = useContext(AppContext);
  const activeStore = store ?? app?.noticeStore;
  const externalNotice = useSyncExternalStore(
    activeStore ? activeStore.subscribe : emptyNoticeSubscribe,
    activeStore ? activeStore.get : getNullNotice,
  );
  const live = activeStore ? externalNotice : (app?.notice ?? null);
  const dismissNotice = onDismiss ?? app?.dismissNotice ?? (() => {});
  const { t } = useI18n();
  // 到时间或点了关闭：往下沉一点淡出，而不是啪一下没了
  const { item: notice, leaving } = usePresence(live);
  if (!notice) return null;
  return (
    <div
      key={notice.id}
      className={`notice-line ${notice.kind === "error" ? "is-error" : ""} ${leaving ? "is-leaving" : ""}`}
      role={notice.kind === "error" ? "alert" : "status"}
    >
      <span>{notice.text}</span>
      {notice.kind === "error" && (
        <button type="button" aria-label={t("关闭提示")} onClick={dismissNotice}>
          <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true"><path d="M.5.5l7 7M7.5.5l-7 7" stroke="currentColor" strokeWidth="1.2" /></svg>
        </button>
      )}
    </div>
  );
}
