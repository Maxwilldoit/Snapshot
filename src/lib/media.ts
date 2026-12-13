import { convertFileSrc } from "@tauri-apps/api/core";

/**
 * 后端 media:// 协议上的资源地址（见 src-tauri/src/media.rs）。
 * 图片、视频和音频交给 WebView 按地址直接去取，不再经 IPC 传 base64 字符串。
 * convertFileSrc 负责各平台的地址形式（Windows 上是 http://media.localhost/…）。
 */
const media = (path: string) => convertFileSrc(path, "media");

export const markupUrl = (session: number) => media(`markup/${session}`);
export const snapshotUrl = (id: string) => media(`snapshot/${id}`);

/** 适配高分屏照片墙的高清缩略图，列表用它；老快照没有时后端现做一张 */
export const thumbUrl = (id: string) => media(`thumb/${id}`);
export const trashThumbUrl = (id: string) => media(`trash-thumb/${id}`);
export const trashImageUrl = (id: string) => media(`trash-image/${id}`);

/** 录屏成品；播放器和封面读取共用支持 Range 的地址 */
export const recordingUrl = (id: string) => media(`recording/${id}`);

/** 剪贴板历史列表用的轻量缩略图（JPEG）；悬停无损预览与放回剪贴板使用原 PNG */
export const clipboardThumbUrl = (id: string) => media(`clipboard-thumb/${id}`);
export const clipboardImageUrl = (id: string) => media(`clipboard/${id}`);

/** 不指定动作时由后端取该形象的默认动作 */
export const petUrl = (assetId: string, entry?: string | null) =>
  media(entry ? `pet/${assetId}/${entry}` : `pet/${assetId}`);

/** 桌宠动作格式；GIF 和 WebM 共用同一套动作目录。 */
export const isWebmEntry = (entry: string | null | undefined) =>
  /(?:^|[.])webm(?:$|[?#])/i.test(entry ?? "");

/** WKWebView on macOS ignores WebM's alpha plane; request it as a second video. */
export function petAlphaUrl(src: string): string | null {
  if (!/Macintosh|Mac OS X/.test(navigator.userAgent)) return null;
  try {
    const url = new URL(src);
    if (url.protocol !== "media:" && url.hostname !== "media.localhost") return null;
    // convertFileSrc may encode the entire path, including its slashes.
    // Preserve that encoding so filenames containing literal '%' are decoded only once.
    if (!/^\/pet(?:-walk)?(?:\/|%2f)/i.test(url.pathname)) return null;
    url.pathname = url.pathname.replace(/^\/pet(?:-walk)?(?=\/|%2f)/i, "/pet-alpha");
    return url.toString();
  } catch {
    return null;
  }
}

/** 拖动桌宠时播的走路动作；横穿画布的由后端改成原地走 */
export const petWalkUrl = (assetId: string, entry: string) => media(`pet-walk/${assetId}/${entry}`);

/** 默认动作的第一帧，静态图。形象架上用它，免得几十个 GIF 一起动 */
export const petThumbUrl = (assetId: string) => media(`pet-thumb/${assetId}`);

/** 按「显示尺寸 × 屏幕缩放」取图标：高分屏上不糊，也不多传 */
export const iconUrl = (pid: number, cssSize: number) =>
  media(`icon/${pid}/${Math.min(256, Math.ceil(cssSize * window.devicePixelRatio))}`);

/** 启动台里的应用图标。id 是后端给的应用 id，不是任意路径 */
export const launchIconUrl = (id: string, cssSize: number) =>
  media(`launch-icon/${id}/${Math.min(256, Math.ceil(cssSize * (window.devicePixelRatio || 1)))}`);

/** 历史角标：按来源应用稳定标识取图标。size 在前，id 是余下整段（可含斜杠的可执行文件路径），
 * 与 soundUrl 一样原样交给 convertFileSrc 编码一次，后端解码后 split_once 取 size、其余当 id。 */
export const appIconUrl = (id: string, cssSize: number) =>
  media(`app-icon/${Math.min(256, Math.ceil(cssSize * (window.devicePixelRatio || 1)))}/${id}`);

/** 旧历史只有应用名称，由本机应用目录解析；取不到真实图标时隐藏角标。 */
export const appNameIconUrl = (name: string, cssSize: number) =>
  media(`app-name-icon/${Math.min(256, Math.ceil(cssSize * (window.devicePixelRatio || 1)))}/${name}`);

/** 后端只放行设置里选定的那一个音效文件 */
export const soundUrl = (path: string) => media(`sound/${path}`);
