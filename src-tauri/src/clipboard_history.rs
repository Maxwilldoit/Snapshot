//! 剪贴板历史：标准版在支持的平台上监听或轮询系统剪贴板，
//! 把新复制的文字和图片存进应用数据目录（索引 clipboard-history.json + 图片 clipboard-history/<id>.png）。
//! 密码管理器标记为敏感的内容（Concealed / transient / x-kde-passwordManagerHint）跳过。
//! 删除单条或清空都立即原子落盘；不支持的平台不启动后台轮询线程。

mod privacy;
pub(crate) use privacy::{ClipboardPrivacy, ExcludedApp};

use super::*;
use image::ImageReader;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, io::Cursor, sync::OnceLock};

/// 最多保留的条数；超出后从最旧的一端连同图片文件一起删。
const MAX_ENTRIES: usize = 500;
/// 单条文字上限（字符数）；再长的复制多半是数据导出，不适合当历史条目。
const MAX_TEXT_CHARS: usize = 100_000;
/// 单张图片像素上限（宽 × 高），约 8K 截图；解码前先按文件头尺寸拦截，避免占满内存。
const MAX_IMAGE_PIXELS: u64 = 40_000_000;
/// 剪贴板列表缩略图尺寸上限（列表显示 max 200×64 CSS，按 2× Retina 留足清晰度）
const CLIP_THUMB_MAX_WIDTH: u32 = 420;
const CLIP_THUMB_MAX_HEIGHT: u32 = 144;
const CLIP_THUMB_JPEG_QUALITY: u8 = 88;
const POLL_INTERVAL: Duration = Duration::from_millis(1000);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClipboardHistoryEntry {
    pub(crate) id: String,
    pub(crate) created_at: u64,
    /// "text" | "image"
    pub(crate) kind: String,
    /// 文字全文；图片条目为空
    pub(crate) text: String,
    /// 图片原始宽高；文字条目为 0
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// 内容哈希：文字按 UTF-8 字节，图片按标准 RGBA 像素与尺寸计算，跨 PNG/TIFF 编码一致
    pub(crate) hash: String,
}

/// 追加时只发送新记录和后端实际保留的条数上限，避免每次复制都传输整份文字历史。
#[derive(Clone, Serialize)]
pub(crate) struct ClipboardAppend {
    entry: ClipboardHistoryEntry,
    limit: usize,
}

impl ClipboardAppend {
    fn new(entry: ClipboardHistoryEntry) -> Self {
        Self {
            entry,
            limit: MAX_ENTRIES,
        }
    }

    fn notify_main(self, app: &AppHandle) {
        let _ = app.emit_to("main", "clipboard-history-changed", self);
    }
}

pub(crate) struct ClipboardHistory {
    path: PathBuf,
    dir: PathBuf,
    entries: Vec<ClipboardHistoryEntry>,
    counter: u64,
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
pub(crate) enum RawClipboardImage {
    /// PNG / TIFF 等编码字节（仅在剪贴板变化后由 macOS 平台层读取）
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Encoded(Vec<u8>),
    /// 已解码的原始 RGBA 像素（Linux X11 arboard 返回值）
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Rgba {
        width: u32,
        height: u32,
        bytes: Vec<u8>,
    },
}

/// 平台采样结果。marker 相同时平台层直接返回 None，不做任何内存拷贝或图像编解码。
pub(crate) struct Sample {
    pub(crate) marker: String,
    /// 密码管理器等标记的敏感内容：跳过，不读也不存
    pub(crate) concealed: bool,
    pub(crate) text: Option<String>,
    pub(crate) image: Option<RawClipboardImage>,
}

impl ClipboardHistory {
    pub(crate) fn load(path: PathBuf, dir: PathBuf) -> Self {
        // 写入中断或备份失败时，备份可能落后。只有主索引能用于清理图片。
        let entries = if let Some(entries) = storage::read_json::<Vec<ClipboardHistoryEntry>>(&path)
        {
            prune_orphan_images(&dir, &entries);
            entries
        } else {
            storage::read_json_backup(&path).unwrap_or_default()
        };
        Self {
            path,
            dir,
            entries,
            counter: 0,
        }
    }

    fn is_head_hash(&self, hash: &str) -> bool {
        self.entries.first().is_some_and(|head| head.hash == hash)
    }

    fn push(
        &mut self,
        kind: &str,
        text: String,
        width: u32,
        height: u32,
        hash: String,
        image: Option<(&[u8], Option<&[u8]>)>,
    ) -> Result<ClipboardHistoryEntry, String> {
        self.counter += 1;
        let created_at = now_millis();
        let entry = ClipboardHistoryEntry {
            id: format!("clip-{created_at}-{}", self.counter),
            created_at,
            kind: kind.into(),
            text,
            width,
            height,
            hash,
        };
        if let Some((bytes, thumb)) = image {
            fs::create_dir_all(&self.dir).map_err(|error| error.to_string())?;
            fs::write(self.dir.join(format!("{}.png", entry.id)), bytes)
                .map_err(|error| error.to_string())?;
            if let Some(thumb_bytes) = thumb {
                let _ = fs::write(thumb_path(&self.dir, &entry.id), thumb_bytes);
            }
        }

        let keep = self.entries.len().min(MAX_ENTRIES - 1);
        let mut next = Vec::with_capacity(keep + 1);
        next.push(&entry);
        next.extend(&self.entries[..keep]);

        let saved = if keep < self.entries.len() {
            storage::write_pruned_json(&self.path, &next)
        } else {
            storage::write_appended_json(&self.path, &next)
        };
        if let Err(error) = saved {
            if image.is_some() {
                remove_image_files(&self.dir, &entry.id);
            }
            return Err(error);
        }

        for old in self.entries.drain(keep..) {
            if old.kind == "image" {
                remove_image_files(&self.dir, &old.id);
            }
        }
        self.entries.insert(0, entry.clone());
        Ok(entry)
    }

    fn remove(&mut self, ids: &[String]) -> Result<(), String> {
        let ids: HashSet<_> = ids.iter().map(String::as_str).collect();
        let keep = |entry: &ClipboardHistoryEntry| !ids.contains(entry.id.as_str());
        let kept: Vec<_> = self.entries.iter().filter(|entry| keep(entry)).collect();
        if kept.len() == self.entries.len() {
            return Ok(());
        }
        storage::write_pruned_json(&self.path, &kept)?;
        self.entries.retain(|entry| {
            let retain = keep(entry);
            if !retain && entry.kind == "image" {
                remove_image_files(&self.dir, &entry.id);
            }
            retain
        });
        Ok(())
    }
}

fn thumb_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.thumb.jpg"))
}

fn remove_image_files(dir: &Path, id: &str) {
    for path in [dir.join(format!("{id}.png")), thumb_path(dir, id)] {
        if let Err(error) = fs::remove_file(&path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                eprintln!(
                    "snapshot: could not remove clipboard image {}: {error}",
                    path.display()
                );
            }
        }
    }
}

fn prune_orphan_images(dir: &Path, entries: &[ClipboardHistoryEntry]) {
    let ids: HashSet<&str> = entries
        .iter()
        .filter(|entry| entry.kind == "image")
        .map(|entry| entry.id.as_str())
        .collect();
    let Ok(files) = fs::read_dir(dir) else {
        return;
    };
    for file in files.flatten() {
        let name = file.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let id = name
            .strip_suffix(".thumb.jpg")
            .or_else(|| name.strip_suffix(".png"));
        if id.is_some_and(|id| id.starts_with("clip-") && !ids.contains(id)) {
            if let Err(error) = fs::remove_file(file.path()) {
                eprintln!(
                    "snapshot: could not remove orphaned clipboard image {}: {error}",
                    file.path().display()
                );
            }
        }
    }
}

fn clipboard_thumb_size(width: u32, height: u32) -> (u32, u32) {
    let width = width.max(1);
    let height = height.max(1);
    if width <= CLIP_THUMB_MAX_WIDTH && height <= CLIP_THUMB_MAX_HEIGHT {
        return (width, height);
    }
    let scale = (CLIP_THUMB_MAX_WIDTH as f64 / width as f64)
        .min(CLIP_THUMB_MAX_HEIGHT as f64 / height as f64);
    (
        ((width as f64 * scale).round() as u32).max(1),
        ((height as f64 * scale).round() as u32).max(1),
    )
}

/// 生成剪贴板列表专用轻量缩略图：透明像素压到白底避免黑块，再以 JPEG 编码。
fn encode_thumbnail(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let (tw, th) = clipboard_thumb_size(image.width(), image.height());
    let resized = image::imageops::thumbnail(image, tw, th);
    let rgb = image::RgbImage::from_fn(tw, th, |x, y| {
        let [r, g, b, a] = resized.get_pixel(x, y).0;
        let alpha = u16::from(a);
        let inv = 255 - alpha;
        image::Rgb([
            ((u16::from(r) * alpha + 255 * inv) / 255) as u8,
            ((u16::from(g) * alpha + 255 * inv) / 255) as u8,
            ((u16::from(b) * alpha + 255 * inv) / 255) as u8,
        ])
    });
    let mut bytes = Vec::new();
    let mut encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, CLIP_THUMB_JPEG_QUALITY);
    encoder
        .encode_image(&rgb)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

pub(crate) use crate::storage::hash_bytes;

/// 图片统一按原始 RGBA 像素与宽高计算哈希，保证 PNG（带色彩配置元数据）与 arboard TIFF 重编码后哈希一致。
pub(crate) fn hash_rgba(width: u32, height: u32, rgba: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(width.to_le_bytes());
    hasher.update(height.to_le_bytes());
    hasher.update(rgba);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn decode_bounded_image(raw: &RawClipboardImage) -> Option<RgbaImage> {
    match raw {
        RawClipboardImage::Encoded(bytes) => {
            let reader = ImageReader::new(Cursor::new(bytes))
                .with_guessed_format()
                .ok()?;
            let (width, height) = reader.into_dimensions().ok()?;
            if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
            {
                return None;
            }
            image::load_from_memory(bytes)
                .ok()
                .map(|img| img.to_rgba8())
        }
        RawClipboardImage::Rgba {
            width,
            height,
            bytes,
        } => {
            if *width == 0
                || *height == 0
                || u64::from(*width) * u64::from(*height) > MAX_IMAGE_PIXELS
            {
                return None;
            }
            RgbaImage::from_raw(*width, *height, bytes.clone())
        }
    }
}

#[derive(Default)]
struct PollState {
    baseline_on_poll: bool,
    last_marker: String,
    /// 本应用写入剪贴板且已存入快照「历史」的图片像素哈希：避免同一张快照在「历史」和「剪贴板」重复出现；
    /// 一旦系统剪贴板切换到其它内容即自动清除，不影响后续从外部手动复制同一张图。
    suppressed_image_hash: Option<String>,
}

/// 串行化后台轮询与本应用的剪贴板写入：写入后同步推进 marker 并记录待跳过的快照哈希。
fn poll_state() -> &'static Mutex<PollState> {
    static STATE: OnceLock<Mutex<PollState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(PollState::default()))
}

/// Advance the generation without requesting clipboard data under the settings lock.
/// XFixes already waits for a new owner event. Poll-only X11 has to baseline by hash.
pub(crate) fn resume() {
    let mut poll = poll_state().lock();
    let marker = os::clipboard_marker();
    poll.baseline_on_poll = marker.is_none();
    poll.last_marker = marker.unwrap_or_default();
    poll.suppressed_image_hash = None;
}

/// 将已存入快照「历史」的图片写入系统剪贴板，但不在「剪贴板」历史中重复记账。
pub(crate) fn copy_snapshot_to_clipboard(image: &RgbaImage) -> Result<(), String> {
    if !os::clipboard_history_supported() {
        return clipboard::copy_image(image);
    }
    let fallback_marker = os::clipboard_marker()
        .is_none()
        .then(|| format!("i:{}", hash_bytes(image.as_raw())));
    let mut poll = poll_state().lock();
    clipboard::copy_image(image)?;
    let image_hash = hash_rgba(image.width(), image.height(), image.as_raw());
    if let Some(marker) = os::clipboard_marker().or(fallback_marker) {
        poll.last_marker = marker;
    }
    poll.suppressed_image_hash = Some(image_hash);
    Ok(())
}

/// X11 优先等待选择通知，服务不支持 XFixes 或连接断开时沿用轮询。
pub(crate) fn start(app: AppHandle) {
    if !os::clipboard_history_supported() {
        return;
    }
    thread::spawn(move || {
        // Subscribe before reading anything. The existing selection belongs to a previous session.
        #[cfg(target_os = "linux")]
        if let Some(changes) = os::ClipboardChanges::subscribe() {
            while changes.wait() {
                sample_change(&app, false);
            }
        }
        resume();
        sample_change(&app, true);
        loop {
            thread::sleep(POLL_INTERVAL);
            sample_change(&app, true);
        }
    });
}

fn sample_change(app: &AppHandle, polling: bool) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let privacy = state.settings.lock().clipboard_privacy.clone();
    if privacy.paused {
        return;
    }
    let (sample, previous_marker, suppressed_before) = {
        let mut poll = poll_state().lock();
        let baseline = polling && std::mem::take(&mut poll.baseline_on_poll);
        let Some(sample) = os::clipboard_sample(&poll.last_marker, &privacy) else {
            return;
        };
        if sample.marker == poll.last_marker {
            return;
        }
        if baseline || sample.concealed {
            poll.last_marker = sample.marker.clone();
            poll.suppressed_image_hash = None;
            return;
        }
        if sample.text.is_some() || sample.image.is_none() {
            poll.suppressed_image_hash = None;
        }
        (
            sample,
            poll.last_marker.clone(),
            poll.suppressed_image_hash.clone(),
        )
    };
    if state.settings.lock().clipboard_privacy != privacy {
        return;
    }
    let mut suppressed_after = suppressed_before.clone();
    match capture_sample(
        &state.clipboard_history,
        &mut suppressed_after,
        &sample,
        &privacy,
    ) {
        Ok(entry) => {
            if let Some(entry) = entry {
                ClipboardAppend::new(entry).notify_main(app);
            }
            let mut poll = poll_state().lock();
            // 只有采集和落盘完成才推进 marker；失败时下一次轮询会重试同一内容。
            if poll.last_marker == previous_marker {
                poll.last_marker = sample.marker.clone();
            }
            if suppressed_after != suppressed_before
                && poll.suppressed_image_hash == suppressed_before
            {
                poll.suppressed_image_hash = suppressed_after;
            }
        }
        Err(error) => {
            eprintln!("snapshot: could not persist clipboard history: {error}");
        }
    }
}

pub(crate) fn record_unarchived(app: &AppHandle, state: &AppState, image: RgbaImage) {
    let sample = Sample {
        marker: String::new(),
        concealed: false,
        text: None,
        image: Some(RawClipboardImage::Rgba {
            width: image.width(),
            height: image.height(),
            bytes: image.into_raw(),
        }),
    };
    let privacy = state.settings.lock().clipboard_privacy.clone();
    if excludes_self(&privacy) {
        return;
    }
    if let Ok(Some(entry)) = capture_sample(&state.clipboard_history, &mut None, &sample, &privacy)
    {
        ClipboardAppend::new(entry).notify_main(app);
    }
}

fn excludes_self(privacy: &ClipboardPrivacy) -> bool {
    privacy.paused
        || (!privacy.excluded_apps.is_empty()
            && os::app_stable_id(std::process::id()).is_some_and(|id| privacy.excludes(&id)))
}

fn capture_sample(
    history_lock: &Mutex<ClipboardHistory>,
    suppressed_image_hash: &mut Option<String>,
    sample: &Sample,
    privacy: &ClipboardPrivacy,
) -> Result<Option<ClipboardHistoryEntry>, String> {
    if privacy.paused || sample.concealed {
        return Ok(None);
    }
    if let Some(text) = sample.text.as_deref() {
        *suppressed_image_hash = None;
        let trimmed = text.trim();
        if trimmed.is_empty() || text.chars().count() > MAX_TEXT_CHARS || privacy.blocks_text(text)
        {
            return Ok(None);
        }
        let hash = hash_bytes(text.as_bytes());
        let mut history = history_lock.lock();
        if history.is_head_hash(&hash) {
            return Ok(None);
        }
        return history
            .push("text", text.to_string(), 0, 0, hash, None)
            .map(Some);
    }

    if let Some(raw_image) = sample.image.as_ref() {
        // 解码与 PNG/缩略图压缩全部放在互斥锁之外，避免阻塞列表读取与 media:// 图片加载。
        let Some(rgba) = decode_bounded_image(raw_image) else {
            *suppressed_image_hash = None;
            return Ok(None);
        };
        let (width, height) = (rgba.width(), rgba.height());
        let hash = hash_rgba(width, height, rgba.as_raw());
        if suppressed_image_hash.as_deref() == Some(hash.as_str()) {
            return Ok(None);
        }
        *suppressed_image_hash = None;
        if history_lock.lock().is_head_hash(&hash) {
            return Ok(None);
        }
        let png = crate::capture::encode_png(&rgba)?;
        let thumb = encode_thumbnail(&rgba).ok();
        let mut history = history_lock.lock();
        if history.is_head_hash(&hash) {
            return Ok(None);
        }
        return history
            .push(
                "image",
                String::new(),
                width,
                height,
                hash,
                Some((&png, thumb.as_deref())),
            )
            .map(Some);
    }

    *suppressed_image_hash = None;
    Ok(None)
}

/// Only enumerate on an explicit visit to privacy settings. Never read window titles.
#[tauri::command]
pub(crate) async fn list_clipboard_apps(app: AppHandle) -> Result<Vec<ExcludedApp>, String> {
    on_worker(app, |_, _| {
        #[cfg(target_os = "macos")]
        let mut apps = os::clipboard_apps();
        #[cfg(not(target_os = "macos"))]
        let mut apps: Vec<_> = Window::all()
            .map_err(|e| format!("无法列出应用：{e}"))?
            .into_iter()
            .filter_map(|window| {
                let id = os::app_stable_id(window.pid().ok()?)?;
                let name = Path::new(&id).file_name()?.to_string_lossy().into_owned();
                Some(ExcludedApp { id, name })
            })
            .collect();
        apps.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        apps.dedup_by(|a, b| a.id == b.id);
        Ok(apps)
    })
    .await
}

#[tauri::command]
pub(crate) async fn list_clipboard_history(
    app: AppHandle,
) -> Result<Vec<ClipboardHistoryEntry>, String> {
    on_worker(app, |_, state| {
        Ok(state.clipboard_history.lock().entries.clone())
    })
    .await
}

#[tauri::command]
pub(crate) async fn delete_clipboard_history(
    app: AppHandle,
    ids: Vec<String>,
) -> Result<(), String> {
    on_worker(app, move |_, state| {
        state.clipboard_history.lock().remove(&ids)
    })
    .await
}

/// 把一条历史重新放回剪贴板，同时以当前时间追加一条新记录（不清理旧条目，保持时间线分明）。
/// 不主动推送 `clipboard-history-changed`，等用户离开剪贴板页再次进入时自然看到新条目。
#[tauri::command]
pub(crate) async fn copy_clipboard_history(
    app: AppHandle,
    id: String,
) -> Result<Option<ClipboardAppend>, String> {
    on_worker(app, move |_app, state| {
        let (entry, dir) = {
            let history = state.clipboard_history.lock();
            (
                history.entries.iter().find(|item| item.id == id).cloned(),
                history.dir.clone(),
            )
        };
        let entry = entry.ok_or("这条剪贴板记录已被删除")?;
        let privacy = state.settings.lock().clipboard_privacy.clone();
        let skip = excludes_self(&privacy);
        if entry.kind == "image" {
            let path = dir.join(format!("{}.png", entry.id));
            let bytes = fs::read(&path).map_err(|_| "记录的图片文件已丢失".to_string())?;
            let image = image::load_from_memory(&bytes)
                .map_err(|error| format!("无法读取记录的图片：{error}"))?
                .to_rgba8();
            if skip {
                copy_snapshot_to_clipboard(&image)?;
                return Ok(None);
            }
            let thumb = fs::read(thumb_path(&dir, &entry.id))
                .ok()
                .or_else(|| encode_thumbnail(&image).ok());
            let fallback_marker = os::clipboard_marker()
                .is_none()
                .then(|| format!("i:{}", hash_bytes(image.as_raw())));
            let created = state.clipboard_history.lock().push(
                "image",
                String::new(),
                entry.width,
                entry.height,
                entry.hash,
                Some((&bytes, thumb.as_deref())),
            )?;
            let mut poll = poll_state().lock();
            if let Err(error) = clipboard::copy_image(&image) {
                drop(poll);
                let rollback = state
                    .clipboard_history
                    .lock()
                    .remove(std::slice::from_ref(&created.id));
                return Err(match rollback {
                    Ok(()) => error,
                    Err(rollback) => format!("{error}；新增历史回滚失败：{rollback}"),
                });
            }
            poll.suppressed_image_hash = None;
            if let Some(marker) = os::clipboard_marker().or(fallback_marker) {
                poll.last_marker = marker;
            }
            Ok(Some(ClipboardAppend::new(created)))
        } else {
            let fallback_marker = os::clipboard_marker()
                .is_none()
                .then(|| format!("t:{}", hash_bytes(entry.text.as_bytes())));
            if skip || privacy.blocks_text(&entry.text) {
                let mut poll = poll_state().lock();
                clipboard::copy_text(entry.text)?;
                poll.suppressed_image_hash = None;
                if let Some(marker) = os::clipboard_marker().or(fallback_marker) {
                    poll.last_marker = marker;
                }
                return Ok(None);
            }
            let created = state.clipboard_history.lock().push(
                "text",
                entry.text.clone(),
                0,
                0,
                entry.hash,
                None,
            )?;
            let mut poll = poll_state().lock();
            if let Err(error) = clipboard::copy_text(entry.text.clone()) {
                drop(poll);
                let rollback = state
                    .clipboard_history
                    .lock()
                    .remove(std::slice::from_ref(&created.id));
                return Err(match rollback {
                    Ok(()) => error,
                    Err(rollback) => format!("{error}；新增历史回滚失败：{rollback}"),
                });
            }
            poll.suppressed_image_hash = None;
            if let Some(marker) = os::clipboard_marker().or(fallback_marker) {
                poll.last_marker = marker;
            }
            Ok(Some(ClipboardAppend::new(created)))
        }
    })
    .await
}

/// media:// 协议取历史图片：先在锁内定位路径，释放锁后再读磁盘文件。
pub(crate) fn read_image(state: &AppState, id: &str) -> Result<Vec<u8>, String> {
    let path = {
        let history = state.clipboard_history.lock();
        let entry = history
            .entries
            .iter()
            .find(|item| item.id == id && item.kind == "image")
            .ok_or("记录不存在")?;
        history.dir.join(format!("{}.png", entry.id))
    };
    fs::read(path).map_err(|_| "记录的图片文件已丢失".to_string())
}

/// media:// 协议取剪贴板列表缩略图：命中磁盘缓存直接返回；旧记录缺缩略图时按原图现做并落盘缓存。
pub(crate) fn read_thumbnail(state: &AppState, id: &str) -> Result<Vec<u8>, String> {
    let (thumb, original) = {
        let history = state.clipboard_history.lock();
        let entry = history
            .entries
            .iter()
            .find(|item| item.id == id && item.kind == "image")
            .ok_or("记录不存在")?;
        (
            thumb_path(&history.dir, &entry.id),
            history.dir.join(format!("{}.png", entry.id)),
        )
    };
    if let Ok(bytes) = fs::read(&thumb) {
        return Ok(bytes);
    }
    let bytes = fs::read(&original).map_err(|_| "记录的图片文件已丢失".to_string())?;
    let image = image::load_from_memory(&bytes)
        .map_err(|error| format!("无法读取记录的图片：{error}"))?
        .to_rgba8();
    let encoded = encode_thumbnail(&image)?;
    let _ = write_cache_atomic(&thumb, &encoded);
    Ok(encoded)
}

#[cfg(test)]
mod mutation_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;
    use std::sync::atomic::AtomicUsize;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
            Self(std::env::temp_dir().join(format!(
                "snapshot-clip-history-{}-{}-{}",
                std::process::id(),
                now_millis(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            )))
        }
        fn history(&self) -> ClipboardHistory {
            ClipboardHistory::load(self.0.join("index.json"), self.0.join("images"))
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn rejected_text_never_enters_index_backup_or_memory() {
        let dir = TestDir::new();
        let history = Mutex::new(dir.history());
        let mut privacy = ClipboardPrivacy::default();
        let capture = |text: &str, concealed: bool, policy: &ClipboardPrivacy| {
            let sample = Sample {
                marker: "1".into(),
                concealed,
                text: Some(text.into()),
                image: None,
            };
            capture_sample(&history, &mut None, &sample, policy).unwrap()
        };
        assert!(capture("export DB_PASSWORD=Abc123!", false, &privacy).is_none());
        assert!(capture("private entry", true, &privacy).is_none());
        privacy.paused = true;
        assert!(capture("paused", false, &privacy).is_none());
        assert!(history.lock().entries.is_empty());
        assert!(!dir.0.exists());
        privacy.paused = false;
        assert!(capture("export DB_PASSWORD=$TOKEN", false, &privacy).is_some());
        assert!(capture("验证码 654321", false, &privacy).is_none());
        assert_eq!(dir.history().entries.len(), 1);
    }

    #[test]
    fn repeated_push_keeps_previous_entry_with_distinct_id_and_order() {
        let dir = TestDir::new();
        let mut history = dir.history();
        let h1 = hash_bytes(b"one");
        let first = history
            .push("text", "one".into(), 0, 0, h1.clone(), None)
            .unwrap();
        let second = history
            .push("text", "two".into(), 0, 0, hash_bytes(b"two"), None)
            .unwrap();
        let recopied = history
            .push("text", "one".into(), 0, 0, h1.clone(), None)
            .unwrap();
        assert_eq!(history.entries.len(), 3);
        assert_ne!(recopied.id, first.id);
        assert_eq!(history.entries[0].id, recopied.id);
        assert_eq!(history.entries[1].id, second.id);
        assert_eq!(history.entries[2].id, first.id);
        assert!(history.is_head_hash(&h1));

        let change = serde_json::to_value(ClipboardAppend::new(recopied.clone())).unwrap();
        assert_eq!(change["entry"]["id"], recopied.id);
        assert_eq!(change["limit"], MAX_ENTRIES);

        let reloaded = dir.history();
        assert_eq!(reloaded.entries.len(), 3);
        assert_eq!(reloaded.entries[0].id, recopied.id);
        assert_eq!(reloaded.entries[2].id, first.id);
    }

    #[test]
    fn backup_recovery_keeps_images_newer_than_the_backup() {
        let dir = TestDir::new();
        let mut history = dir.history();
        history
            .push("text", "first".into(), 0, 0, "a".into(), None)
            .unwrap();
        let stale = fs::read(&history.path).unwrap();
        let entry = history
            .push(
                "image",
                String::new(),
                1,
                1,
                "b".into(),
                Some((b"image", Some(b"thumb"))),
            )
            .unwrap();
        let png = history.dir.join(format!("{}.png", entry.id));
        let thumb = thumb_path(&history.dir, &entry.id);
        let index = history.path.clone();
        let original = fs::read(&index).unwrap();
        drop(history);

        fs::write(json_backup_path(&index), stale).unwrap();
        fs::remove_file(&index).unwrap();
        assert_eq!(dir.history().entries.len(), 1);
        fs::write(&index, "{").unwrap();
        assert_eq!(dir.history().entries.len(), 1);
        fs::write(&index, original).unwrap();
        assert_eq!(dir.history().entries[0].id, entry.id);
        assert_eq!(fs::read(png).unwrap(), b"image");
        assert_eq!(fs::read(thumb).unwrap(), b"thumb");
    }

    #[test]
    fn clipboard_image_survives_recovery_then_copy_then_restart() {
        let dir = TestDir::new();
        let mut history = dir.history();
        history
            .push("text", "before".into(), 0, 0, "a".into(), None)
            .unwrap();
        let entry = history
            .push(
                "image",
                String::new(),
                1,
                1,
                "b".into(),
                Some((b"image", Some(b"thumb"))),
            )
            .unwrap();
        fs::write(&history.path, "{").unwrap();
        drop(history);

        let mut recovered = dir.history();
        assert_eq!(recovered.entries[0].id, entry.id);
        recovered
            .push("text", "after".into(), 0, 0, "c".into(), None)
            .unwrap();
        drop(recovered);

        let next = dir.history();
        assert_eq!(next.entries[1].id, entry.id);
        assert_eq!(
            fs::read(next.dir.join(format!("{}.png", entry.id))).unwrap(),
            b"image"
        );
        assert_eq!(
            fs::read(thumb_path(&next.dir, &entry.id)).unwrap(),
            b"thumb"
        );
    }

    #[test]
    fn orphan_cleanup_requires_a_readable_index() {
        let dir = TestDir::new();
        let mut history = dir.history();
        history
            .push("text", "keep".into(), 0, 0, "hash".into(), None)
            .unwrap();
        let orphan = history.dir.join("clip-deleted-1.png");
        fs::create_dir_all(&history.dir).unwrap();
        fs::write(&orphan, b"orphan").unwrap();
        drop(history);
        let _ = dir.history();
        assert!(!orphan.exists());

        let protected = dir.0.join("images").join("clip-unknown-2.png");
        fs::write(&protected, b"do-not-delete").unwrap();
        fs::write(dir.0.join("index.json"), "{").unwrap();
        fs::write(json_backup_path(&dir.0.join("index.json")), "{").unwrap();
        let _ = dir.history();
        assert!(protected.exists());
    }

    #[test]
    fn recopied_image_owns_independent_files_when_original_is_removed() {
        let dir = TestDir::new();
        let mut history = dir.history();
        let img = RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 255]));
        let png = crate::capture::encode_png(&img).unwrap();
        let thumb = encode_thumbnail(&img).unwrap();
        let hash = hash_rgba(4, 4, img.as_raw());
        let first = history
            .push(
                "image",
                String::new(),
                4,
                4,
                hash.clone(),
                Some((&png, Some(&thumb))),
            )
            .unwrap();
        let recopied = history
            .push(
                "image",
                String::new(),
                4,
                4,
                hash,
                Some((&png, Some(&thumb))),
            )
            .unwrap();
        assert_eq!(history.entries.len(), 2);
        assert_ne!(first.id, recopied.id);

        history.remove(std::slice::from_ref(&first.id)).unwrap();
        assert!(!history.dir.join(format!("{}.png", first.id)).exists());
        assert!(!thumb_path(&history.dir, &first.id).exists());
        assert!(history.dir.join(format!("{}.png", recopied.id)).exists());
        assert!(thumb_path(&history.dir, &recopied.id).exists());
    }

    #[test]
    fn canonical_pixel_hash_matches_across_png_and_tiff_encodings() {
        let original = RgbaImage::from_fn(4, 3, |x, y| {
            image::Rgba([x as u8 * 40, y as u8 * 60, 128, 255])
        });
        let png = crate::capture::encode_png(&original).unwrap();
        let mut tiff = Vec::new();
        image::codecs::tiff::TiffEncoder::new(Cursor::new(&mut tiff))
            .write_image(
                original.as_raw(),
                original.width(),
                original.height(),
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        assert_ne!(hash_bytes(&png), hash_bytes(&tiff));
        let from_png = decode_bounded_image(&RawClipboardImage::Encoded(png)).unwrap();
        let from_tiff = decode_bounded_image(&RawClipboardImage::Encoded(tiff)).unwrap();
        assert_eq!(
            hash_rgba(from_png.width(), from_png.height(), from_png.as_raw()),
            hash_rgba(from_tiff.width(), from_tiff.height(), from_tiff.as_raw()),
        );
    }

    #[test]
    fn oversized_dimensions_are_rejected_without_panicking() {
        let rejected = decode_bounded_image(&RawClipboardImage::Rgba {
            width: 10_000,
            height: 5_000,
            bytes: Vec::new(),
        });
        assert!(rejected.is_none());
    }

    #[test]
    fn deleted_text_cannot_return_from_backup() {
        let dir = TestDir::new();
        let mut history = dir.history();
        let private = history
            .push("text", "private".into(), 0, 0, "1".into(), None)
            .unwrap();
        history
            .push("text", "keep".into(), 0, 0, "2".into(), None)
            .unwrap();
        history.remove(&[private.id]).unwrap();
        fs::write(&history.path, "{").unwrap();
        assert_eq!(dir.history().entries.len(), 1);
        assert_eq!(dir.history().entries[0].text, "keep");
    }

    #[test]
    fn remove_deletes_image_files_and_keeps_the_rest() {
        let dir = TestDir::new();
        let mut history = dir.history();
        let img = RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255]));
        let png = crate::capture::encode_png(&img).unwrap();
        let thumb = encode_thumbnail(&img).unwrap();
        let image_entry = history
            .push(
                "image",
                String::new(),
                2,
                2,
                hash_rgba(2, 2, img.as_raw()),
                Some((&png, Some(&thumb))),
            )
            .unwrap();
        let text_entry = history
            .push("text", "keep".into(), 0, 0, hash_bytes(b"keep"), None)
            .unwrap();
        let image_path = history.dir.join(format!("{}.png", image_entry.id));
        let thumb_file = thumb_path(&history.dir, &image_entry.id);
        assert!(image_path.exists());
        assert!(thumb_file.exists());
        history
            .remove(std::slice::from_ref(&image_entry.id))
            .unwrap();
        assert!(!image_path.exists());
        assert!(!thumb_file.exists());
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].id, text_entry.id);
    }

    #[test]
    fn failed_remove_preserves_memory_entries_and_image_file() {
        let dir = TestDir::new();
        let mut history = dir.history();
        let img = RgbaImage::from_pixel(2, 2, image::Rgba([9, 8, 7, 255]));
        let png = crate::capture::encode_png(&img).unwrap();
        let image_entry = history
            .push(
                "image",
                String::new(),
                2,
                2,
                hash_rgba(2, 2, img.as_raw()),
                Some((&png, None)),
            )
            .unwrap();
        let image_path = history.dir.join(format!("{}.png", image_entry.id));
        // 把索引路径指向一个已存在的目录，强制原子写盘失败
        let bad_dir = dir.0.join("unwritable-index-dir");
        fs::create_dir_all(&bad_dir).unwrap();
        history.path = bad_dir;

        assert!(history
            .remove(std::slice::from_ref(&image_entry.id))
            .is_err());
        assert_eq!(history.entries.len(), 1);
        assert!(image_path.exists());
    }

    #[test]
    fn cap_evicts_oldest_entries_with_their_files() {
        let dir = TestDir::new();
        let mut history = dir.history();
        for index in 0..(MAX_ENTRIES + 3) {
            let text = format!("entry-{index}");
            history
                .push(
                    "text",
                    text.clone(),
                    0,
                    0,
                    hash_bytes(text.as_bytes()),
                    None,
                )
                .unwrap();
        }
        assert_eq!(history.entries.len(), MAX_ENTRIES);
        assert_eq!(
            history.entries[0].text,
            format!("entry-{}", MAX_ENTRIES + 2)
        );
        assert!(!history.entries.iter().any(|item| item.text == "entry-0"));
    }

    #[test]
    fn clipboard_thumbnails_bound_dimensions_and_encode_valid_jpeg() {
        assert_eq!(clipboard_thumb_size(2560, 1440), (256, 144));
        assert_eq!(clipboard_thumb_size(2400, 300), (420, 53));
        assert_eq!(clipboard_thumb_size(100, 80), (100, 80));

        let sample = RgbaImage::from_pixel(320, 200, image::Rgba([20, 120, 210, 128]));
        let bytes = encode_thumbnail(&sample).unwrap();
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (230, 144));
    }

    #[test]
    fn hash_is_stable_and_content_sensitive() {
        assert_eq!(hash_bytes(b"abc"), hash_bytes(b"abc"));
        assert_ne!(hash_bytes(b"abc"), hash_bytes(b"abd"));
    }

    #[test]
    fn suppressed_snapshot_image_is_skipped_until_clipboard_moves_on() {
        let dir = TestDir::new();
        let history = Mutex::new(dir.history());
        let snapshot = RgbaImage::from_pixel(6, 4, image::Rgba([42, 84, 168, 255]));
        let png = crate::capture::encode_png(&snapshot).unwrap();
        let mut suppressed = Some(hash_rgba(
            snapshot.width(),
            snapshot.height(),
            snapshot.as_raw(),
        ));

        let snap_sample = Sample {
            marker: "m1".into(),
            concealed: false,
            text: None,
            image: Some(RawClipboardImage::Encoded(png.clone())),
        };
        assert!(capture_sample(
            &history,
            &mut suppressed,
            &snap_sample,
            &ClipboardPrivacy::default()
        )
        .unwrap()
        .is_none());
        assert!(history.lock().entries.is_empty());
        assert!(suppressed.is_some());

        // 复制另一段文字后，抑制标记自动清除
        let text_sample = Sample {
            marker: "m2".into(),
            concealed: false,
            text: Some("external text".into()),
            image: None,
        };
        assert!(capture_sample(
            &history,
            &mut suppressed,
            &text_sample,
            &ClipboardPrivacy::default()
        )
        .unwrap()
        .is_some());
        assert!(suppressed.is_none());
        assert_eq!(history.lock().entries.len(), 1);

        // 之后若用户从外部手动复制同一张图片，仍能正常记入剪贴板历史
        let external_image_sample = Sample {
            marker: "m3".into(),
            concealed: false,
            text: None,
            image: Some(RawClipboardImage::Encoded(png)),
        };
        let added = capture_sample(
            &history,
            &mut suppressed,
            &external_image_sample,
            &ClipboardPrivacy::default(),
        )
        .unwrap()
        .expect("external image copy should be recorded");
        assert_eq!(added.kind, "image");
        assert_eq!(history.lock().entries.len(), 2);
    }

    #[test]
    fn legacy_clipboard_history_json_remains_readable() {
        let dir = TestDir::new();
        fs::create_dir_all(&dir.0).unwrap();
        let path = dir.0.join("clipboard-history.json");
        let legacy = r#"[
            {
                "id": "clip-1",
                "createdAt": 1700000000000,
                "kind": "text",
                "text": "hello world",
                "width": 0,
                "height": 0,
                "hash": "abc123",
                "retiredExtraField": "ignored"
            }
        ]"#;
        fs::write(&path, legacy).unwrap();
        let history = ClipboardHistory::load(path, dir.0.join("clipboard-history"));
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].id, "clip-1");
        assert_eq!(history.entries[0].text, "hello world");
    }
}
