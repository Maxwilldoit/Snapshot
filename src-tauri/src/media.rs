//! 应用自己的媒体协议 `media://`：页面里的 `<img>` / `<video>` / `<audio>` 直接向后端要文件字节。
//!
//! 原先是把文件读出来转成 base64 字符串，再经 IPC 塞给页面：历史页一打开就把每张快照的
//! 原图全转一遍（上限 200 张，全攥在页面内存里），桌宠每换一个动作就重新解一次压缩包、
//! 重新编码一遍。走协议后，字节直接进 WebView 的图片管线，懒加载、缓存、解码都交给浏览器。
//!
//! 只认下面几种路径，每种都先在设置 / 索引里按 id 查到真实文件，页面拿不到任意文件的读权限：
//!   region/<选区会话编号>           只对发起选择的窗口可用
//!   markup/<标注会话 id>             按当前会话读取源图
//!   snapshot/<快照 id>
//!   thumb/<快照 id>              缩略图（没有就现做）
//!   trash-thumb/<回收站条目 id>   回收站列表缩略图
//!   trash-image/<回收站条目 id>   仅主窗口按需预览，不缓存原图
//!   recording/<录像 id>          录屏成品，支持 HTTP Range（播放器要拖动进度条）
//!   recording-index/<录像 id>    Linux 回放按关键帧定位
//!   pet/<形象 id>[/<压缩包内的动作路径>]
//!   pet-alpha/<形象 id>[/<动作路径>]  WebM 的独立透明通道（macOS 视频合成用）
//!   pet-walk/<形象 id>/<动作路径>  拖动时播的走路动作（横穿画布的改成原地走）
//!   pet-thumb/<形象 id>          默认动作的第一帧
//!   icon/<pid>/<边长>
//!   sound/<设置里选定、已复制进应用数据目录的自定义音效路径>

use super::*;
use percent_encoding::percent_decode_str;
use tauri::http::{header, Request, Response, StatusCode};

pub(crate) const SCHEME: &str = "media";

struct Media {
    mime: &'static str,
    /// 内容永不变（快照文件按 id 落盘后不再改写），可以让 WebView 长期缓存
    immutable: bool,
    bytes: Vec<u8>,
}

pub(crate) fn handle(
    context: tauri::UriSchemeContext<'_, tauri::Wry>,
    request: Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    let app = context.app_handle().clone();
    let label = context.webview_label().to_owned();
    // 读盘、解压、取图标都会阻塞，挪到阻塞线程池，别占住 WebView 发请求的线程
    tauri::async_runtime::spawn_blocking(move || {
        let path = percent_decode_str(request.uri().path().trim_start_matches('/'))
            .decode_utf8_lossy()
            .into_owned();
        let response = match path.split_once('/') {
            Some(("recording", id)) => {
                recording_response(&app, id, request.headers().get(header::RANGE))
            }
            Some(("region" | "markup" | "trash-image", _)) => {
                let mut response = if window_media_allowed(&label, &path) {
                    into_response(serve(&app, &path))
                } else {
                    into_response(Err("资源路径不完整".into()))
                };
                response.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("no-store"),
                );
                response
            }
            _ => into_response(serve(&app, &path)),
        };
        // macOS 的 WKURLSchemeTask 在主线程取消。若在后台线程回包，Wry 的
        // 有效性检查与 didReceiveResponse 之间可能被取消，抛出 "This task has
        // already been stopped"；release 的 panic=abort 无法捕获这个异常。
        // 只把回包交回主线程，与 stop 回调串行执行，读盘/解压仍留在后台。
        #[cfg(target_os = "macos")]
        if let Err(error) = app.run_on_main_thread(move || responder.respond(response)) {
            eprintln!("snapshot: could not dispatch media response: {error}");
        }
        #[cfg(not(target_os = "macos"))]
        responder.respond(response);
    });
}

fn window_media_allowed(label: &str, path: &str) -> bool {
    match path.split_once('/') {
        Some(("region", target)) => label == overlay::REGION_LABEL && target.parse::<u64>().is_ok(),
        Some(("markup", _)) => label == "annotate",
        Some(("trash-image", _)) => label == "main",
        _ => false,
    }
}

fn into_response(result: Result<Media, String>) -> Response<Vec<u8>> {
    let builder = Response::builder();
    let built = match result {
        Ok(media) => builder
            .header(header::CONTENT_TYPE, media.mime)
            // 透明 WebM 只用于桌宠命中区计算；允许本机页面读取像素，同时不改动缓存语义。
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .header(
                header::CACHE_CONTROL,
                if media.immutable {
                    "max-age=31536000, immutable"
                } else {
                    "no-cache"
                },
            )
            .body(media.bytes),
        Err(message) => builder
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(message.into_bytes()),
    };
    built.unwrap_or_default()
}

fn recording_response(
    app: &AppHandle,
    id: &str,
    range: Option<&tauri::http::HeaderValue>,
) -> Response<Vec<u8>> {
    let state = app.state::<AppState>();
    let range = range.and_then(|value| value.to_str().ok());
    match recording::read_range(&state, id, range) {
        Ok((total, span, bytes)) => recording_byte_response(total, span, bytes),
        Err(message) => into_response(Err(message)),
    }
}

fn recording_byte_response(
    total: u64,
    span: recording::RecordingRange,
    bytes: Vec<u8>,
) -> Response<Vec<u8>> {
    use recording::RecordingRange::{Full, Partial, Unsatisfiable};

    let builder = Response::builder()
        .header(header::CONTENT_TYPE, "video/mp4")
        .header(header::CONTENT_LENGTH, bytes.len().to_string())
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ACCESS_CONTROL_EXPOSE_HEADERS, "Content-Range")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    let builder = match span {
        Partial(start, end) => builder.status(StatusCode::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total}"),
        ),
        Full => builder,
        Unsatisfiable => {
            return builder
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{total}"))
                .header(header::CACHE_CONTROL, "no-store")
                .body(bytes)
                .unwrap_or_default();
        }
    };
    builder
        .header(header::CACHE_CONTROL, "max-age=31536000, immutable")
        .body(bytes)
        .unwrap_or_default()
}

fn serve(app: &AppHandle, path: &str) -> Result<Media, String> {
    let state = app.state::<AppState>();
    let (kind, rest) = path.split_once('/').ok_or("资源路径不完整")?;
    match kind {
        #[cfg(target_os = "linux")]
        "recording-index" => Ok(Media {
            mime: "application/json",
            immutable: false,
            bytes: recording::playback_index(&state, rest)?,
        }),
        "region" => Ok(Media {
            mime: "application/octet-stream",
            immutable: false,
            bytes: overlay::region_image(rest)?,
        }),
        "markup" => {
            let (mime, bytes) = capture::markup_source(&state, rest)?;
            Ok(Media {
                mime,
                immutable: false,
                bytes,
            })
        }
        "snapshot" => {
            let (mime, bytes) = snapshots::read_snapshot(&state, rest)?;
            Ok(Media {
                mime,
                immutable: true,
                bytes,
            })
        }
        "thumb" => Ok(Media {
            mime: "image/jpeg",
            immutable: true,
            bytes: snapshots::read_thumbnail(&state, rest)?,
        }),
        "trash-thumb" => Ok(Media {
            mime: "image/jpeg",
            immutable: true,
            bytes: trash::read_thumbnail(&state, rest)?,
        }),
        "trash-image" => {
            let (mime, bytes) = trash::read_image(&state, rest)?;
            Ok(Media {
                mime,
                immutable: false,
                bytes,
            })
        }
        #[cfg(not(feature = "lite"))]
        "clipboard" => Ok(Media {
            mime: "image/png",
            immutable: true,
            bytes: clipboard_history::read_image(&state, rest)?,
        }),
        #[cfg(not(feature = "lite"))]
        "clipboard-thumb" => Ok(Media {
            mime: "image/jpeg",
            immutable: true,
            bytes: clipboard_history::read_thumbnail(&state, rest)?,
        }),
        #[cfg(not(feature = "lite"))]
        "pet-thumb" => Ok(Media {
            mime: "image/png",
            immutable: false,
            bytes: pet::read_thumbnail(&state, rest)?,
        }),
        #[cfg(not(feature = "lite"))]
        "pet" | "pet-alpha" => {
            let (id, entry) = match rest.split_once('/') {
                Some((id, entry)) => (id, Some(entry)),
                None => (rest, None),
            };
            let bytes = if kind == "pet-alpha" {
                pet::read_alpha_animation(&state, id, entry)?
            } else {
                pet::read_animation(&state, id, entry)?
            };
            Ok(Media {
                mime: pet::animation_mime(&bytes),
                immutable: false,
                bytes,
            })
        }
        #[cfg(not(feature = "lite"))]
        "pet-walk" => {
            let (id, entry) = rest.split_once('/').ok_or("走路动作路径不完整")?;
            let bytes = pet::read_walk(&state, id, entry)?;
            Ok(Media {
                mime: pet::animation_mime(&bytes),
                immutable: false,
                bytes,
            })
        }
        #[cfg(not(target_os = "macos"))]
        #[cfg(not(feature = "lite"))]
        "launch-icon" => {
            let (id, size) = rest.rsplit_once('/').ok_or("图标路径不完整")?;
            let size = size
                .parse::<u32>()
                .map_err(|_| "图标尺寸无效".to_string())?
                .clamp(16, 256);
            Ok(Media {
                mime: "image/png",
                immutable: false,
                bytes: launchpad::icon_bytes(&state, id, size)?,
            })
        }
        "icon" => {
            let (pid, size) = rest.split_once('/').ok_or("图标路径不完整")?;
            let pid = pid.parse().map_err(|_| "pid 无效".to_string())?;
            let size = size
                .parse::<u32>()
                .map_err(|_| "图标尺寸无效".to_string())?
                .clamp(16, 256);
            let bytes = process_icon_bytes(&state, pid, size).ok_or("这个进程没有可用的图标")?;
            Ok(Media {
                mime: "image/png",
                immutable: false,
                bytes,
            })
        }
        // 历史角标：按来源应用稳定标识取图标。size 在前，id 是余下整段（前端已 percent-encode，
        // 这里解码后可能含斜杠，如可执行文件路径），所以用 split_once 取 size、其余都当 id。
        "app-icon" | "app-name-icon" => {
            let (size, id) = rest.split_once('/').ok_or("图标路径不完整")?;
            let size = size
                .parse::<u32>()
                .map_err(|_| "图标尺寸无效".to_string())?
                .clamp(16, 256);
            let bytes = app_icon_bytes(&state, kind, id, size).ok_or("这个应用没有可用的图标")?;
            Ok(Media {
                mime: "image/png",
                immutable: false,
                bytes,
            })
        }
        "sound" => {
            // 只放行设置里选定的那一个文件，不能借这个口子读别的路径
            let configured = state.settings.lock().custom_sound_path.clone();
            if configured.as_deref() != Some(rest)
                || !settings::is_stored_sound(&state.sounds_dir, rest)
            {
                return Err("只能读取设置里选定的音效文件".into());
            }
            let bytes = fs::read(rest).map_err(|_| "音效文件已被移动或删除".to_string())?;
            Ok(Media {
                mime: audio_mime(rest),
                immutable: false,
                bytes,
            })
        }
        _ => Err(format!("未知的资源类型：{kind}")),
    }
}

const MAX_ICON_CACHE_ENTRIES: usize = 256;

/// 按进程 pid 取图标：先解析实时进程的稳定应用标识（bundle id / exe 路径）作缓存键，
/// 既避免 PID 被系统复用后命中旧进程图标，又避免与 `app-icon` 静态包图标键冲突；缓存容量封顶。
fn process_icon_bytes(state: &AppState, pid: u32, size: u32) -> Option<Vec<u8>> {
    if let Some(stable_id) = os::app_stable_id(pid) {
        let key = format!("pid-icon/{size}/{stable_id}");
        if let Some(bytes) = state.app_icons.lock().get(&key) {
            return Some(bytes.clone());
        }
        if let Some(bytes) =
            os::app_icon_png(pid, size).or_else(|| os::app_icon_for_id(&stable_id, size))
        {
            let mut cache = state.app_icons.lock();
            if cache.len() >= MAX_ICON_CACHE_ENTRIES {
                cache.clear();
            }
            cache.insert(key, bytes.clone());
            return Some(bytes);
        }
    }
    os::app_icon_png(pid, size)
}

/// 历史角标图标：先查内存缓存，没有再按稳定标识取一次并缓存。
/// 应用退出后图标不变，进程重启再取一次即可，不落盘——内存缓存最轻。
fn app_icon_bytes(state: &AppState, kind: &str, id: &str, size: u32) -> Option<Vec<u8>> {
    let key = format!("{kind}/{size}/{id}");
    if let Some(bytes) = state.app_icons.lock().get(&key) {
        return Some(bytes.clone());
    }
    let bytes = if kind == "app-name-icon" {
        #[cfg(target_os = "macos")]
        let icon = os::app_icon_for_name(id, size);
        #[cfg(not(target_os = "macos"))]
        #[cfg(not(feature = "lite"))]
        let icon = launchpad::icon_bytes_for_name(state, id, size);
        #[cfg(all(not(target_os = "macos"), feature = "lite"))]
        let icon = None;
        icon
    } else {
        os::app_icon_for_id(id, size)
    }?;
    let mut cache = state.app_icons.lock();
    if cache.len() >= MAX_ICON_CACHE_ENTRIES {
        cache.clear();
    }
    cache.insert(key, bytes.clone());
    Some(bytes)
}

fn audio_mime(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".mp3") {
        "audio/mpeg"
    } else if lower.ends_with(".wav") {
        "audio/wav"
    } else if lower.ends_with(".ogg") {
        "audio/ogg"
    } else if lower.ends_with(".m4a") {
        "audio/mp4"
    } else {
        "application/octet-stream"
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn private_media_is_scoped_to_its_window() {
        assert!(window_media_allowed("region-picker", "region/1"));
        assert!(!window_media_allowed("region-1", "region/1"));
        assert!(!window_media_allowed("region-picker", "region/-1"));
        assert!(!window_media_allowed("pet", "region/1"));
        assert!(window_media_allowed("annotate", "markup/1"));
        assert!(!window_media_allowed("main", "markup/1"));
        assert!(window_media_allowed("main", "trash-image/123-1-0"));
        assert!(!window_media_allowed("pet", "trash-image/123-1-0"));
    }

    use super::*;

    #[test]
    fn recording_headers_describe_the_body_and_the_complete_file() {
        use recording::RecordingRange::{Full, Partial, Unsatisfiable};

        let response = recording_byte_response(10, Partial(2, 4), b"234".to_vec());
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            response.headers()[header::ACCESS_CONTROL_EXPOSE_HEADERS],
            "Content-Range"
        );
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 2-4/10");
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "3");
        assert_eq!(response.headers()[header::ACCEPT_RANGES], "bytes");
        assert_eq!(response.body(), b"234");

        let response = recording_byte_response(10, Unsatisfiable, Vec::new());
        assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes */10");
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "0");
        assert!(response.body().is_empty());

        let response = recording_byte_response(3, Full, b"123".to_vec());
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!response.headers().contains_key(header::CONTENT_RANGE));
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "3");
    }

    #[test]
    fn audio_types_follow_the_import_filter() {
        // 与设置页「导入音效」的扩展名过滤一一对应
        assert_eq!(audio_mime("C:/a/Shutter.MP3"), "audio/mpeg");
        assert_eq!(audio_mime("/a/b.wav"), "audio/wav");
        assert_eq!(audio_mime("/a/b.ogg"), "audio/ogg");
        assert_eq!(audio_mime("/a/b.m4a"), "audio/mp4");
    }

    #[test]
    fn failures_become_404_with_a_readable_reason() {
        let response = into_response(Err("找不到这条快照".into()));
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            String::from_utf8(response.body().clone()).unwrap(),
            "找不到这条快照"
        );
    }

    #[test]
    fn only_snapshots_are_cached_long_term() {
        let snapshot = into_response(Ok(Media {
            mime: "image/png",
            immutable: true,
            bytes: vec![1],
        }));
        assert_eq!(
            snapshot.headers()[header::CACHE_CONTROL],
            "max-age=31536000, immutable"
        );
        assert_eq!(snapshot.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        let pet = into_response(Ok(Media {
            mime: "image/gif",
            immutable: false,
            bytes: vec![1],
        }));
        assert_eq!(pet.headers()[header::CACHE_CONTROL], "no-cache");
    }

    #[test]
    #[cfg(not(feature = "lite"))]
    fn pet_media_type_comes_from_the_container_bytes() {
        assert_eq!(pet::animation_mime(b"GIF89a"), "image/gif");
        assert_eq!(
            pet::animation_mime(&[0x1A, 0x45, 0xDF, 0xA3, 0x00]),
            "video/webm"
        );
    }
}
