/** 只在主窗口空闲时预读。部分 WebView 没有 requestIdleCallback。 */
function whenIdle(run: () => void) {
  if (typeof window.requestIdleCallback === "function") {
    const id = window.requestIdleCallback(run, { timeout: 800 });
    return () => window.cancelIdleCallback(id);
  }
  const id = window.setTimeout(run, 150);
  return () => window.clearTimeout(id);
}

type ListSnapshot<T> = { items: T[] | null; error: Error | null };

/** 剪贴板和回收站只保留数据。打开页面时复用空闲时发起的请求，不常驻隐藏的列表组件。 */
export function createLibraryList<T extends { id: string }>(
  load: () => Promise<T[]>,
  firstScreen: (items: T[]) => string[],
) {
  const listeners = new Set<() => void>();
  const observers = new Set<() => void>();
  let snapshot: ListSnapshot<T> = { items: null, error: null };
  let pending: Promise<void> | null = null;
  let cancelIdle: (() => void) | undefined;
  let watching = false;
  let warming = false;
  let viewportHeight = 0;
  let priority = new Set<string>();
  const thumbnails = new Map<string, HTMLImageElement>();

  function selectThumbnails(items: T[]) {
    viewportHeight = window.innerHeight;
    priority = new Set(firstScreen(items));
    for (const url of thumbnails.keys()) {
      if (!priority.has(url)) thumbnails.delete(url);
    }
  }

  // 逐张解码，避免首次打开回收站时并发解压多张大截图。换批次就停止旧队列。
  async function warmThumbnails(items: T[]) {
    for (const url of priority) {
      if (!watching || snapshot.items !== items || document.hidden || listeners.size) break;
      if (thumbnails.has(url)) continue;
      const image = new Image();
      image.decoding = "async";
      image.fetchPriority = "low";
      image.src = url;
      try {
        await image.decode();
        if (watching && snapshot.items === items) thumbnails.set(url, image);
      } catch {
        // 单张缩略图失败不影响其余记录，页面的 img 仍会正常尝试加载。
      }
    }
  }

  function schedule() {
    if (!watching || document.hidden || listeners.size || cancelIdle || pending) return;
    cancelIdle = whenIdle(() => {
      cancelIdle = undefined;
      if (document.hidden || listeners.size || snapshot.error) return;
      const { items } = snapshot;
      if (items === null) return void read("idle");
      if (warming) return;
      if (viewportHeight !== window.innerHeight) selectThumbnails(items);
      warming = true;
      void warmThumbnails(items).finally(() => {
        warming = false;
        if (snapshot.items !== items || viewportHeight !== window.innerHeight) schedule();
      });
    });
  }

  function publish(next: ListSnapshot<T>) {
    snapshot = next;
    listeners.forEach((notify) => notify());
    observers.forEach((notify) => notify());
  }

  function replace(items: T[]) {
    // 两种列表中的记录内容不变，改图或重新复制会生成新 ID。
    const old = snapshot.items;
    if (old?.length === items.length && old.every((item, i) => item.id === items[i].id)) {
      pending = null;
      return;
    }
    selectThumbnails(items);
    pending = null;
    publish({ items, error: null });
    schedule();
  }

  function read(source: "idle" | "page" = "page") {
    if (pending) return pending;
    if (!listeners.size && snapshot.error) snapshot = { items: null, error: null };
    const request = Promise.resolve().then(load).then((items) => {
      if (pending === request) replace(items);
    }).catch((error: unknown) => {
      if (pending !== request) return;
      pending = null;
      // 换页过渡期间的主动读取也算前台请求。仅在后台失败时静默等下次打开。
      const reason = error instanceof Error ? error : new Error(String(error));
      publish({ items: null, error: source === "page" || listeners.size ? reason : null });
    });
    pending = request;
    return request;
  }

  function invalidate() {
    pending = null;
    if (listeners.size) return read();
    snapshot = { items: null, error: null };
    schedule();
  }

  return {
    getSnapshot: () => snapshot,
    // WKWebView 的 lazy 图片会再次请求已解码的 media:// URL，首屏必须在设置 src 前选择 eager。
    thumbnailLoading: (url: string): "eager" | "lazy" => priority.has(url) ? "eager" : "lazy",
    subscribe(listener: () => void) {
      listeners.add(listener);
      if (snapshot.items === null && !snapshot.error) void read();
      return () => {
        listeners.delete(listener);
        schedule();
      };
    },
    observe(listener: () => void) {
      observers.add(listener);
      return () => {
        observers.delete(listener);
      };
    },
    start() {
      watching = true;
      document.addEventListener("visibilitychange", schedule);
      window.addEventListener("resize", schedule);
      schedule();
      return () => {
        watching = false;
        document.removeEventListener("visibilitychange", schedule);
        window.removeEventListener("resize", schedule);
        cancelIdle?.();
        cancelIdle = undefined;
        thumbnails.clear();
        if (!listeners.size) pending = null;
      };
    },
    invalidate,
    read,
    replace,
  };
}
