use super::*;
use crate::capture_timing::CaptureTrace;
use crate::trash::{self, TrashEntry, TrashMedia};
use image::buffer::ConvertBuffer;
use serde::Deserialize;
use std::collections::HashSet;

mod recovery;

/// 缩略图的目标高度（像素）。历史照片墙卡片最高约 300px CSS，按 2× Retina 留足清晰度
const THUMB_HEIGHT: u32 = 600;
/// 超宽截图（带鱼屏、横向长图）缩略图的宽度上限
const THUMB_MAX_WIDTH: u32 = 1600;
/// 历史与回收站缩略图 JPEG 编码质量（高清晰度减少界面文字周围的压缩噪点）
const THUMB_JPEG_QUALITY: u8 = 90;
/// 升级缩略图规格后更换缓存后缀，让已有历史的旧 180px 缩略图自动重建高清版
const THUMB_SUFFIX: &str = ".v2.jpg";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotRecord {
    pub(crate) id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) favorite: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) pinned: bool,
    pub(crate) file_name: String,
    pub(crate) app_name: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) size_bytes: u64,
    pub(crate) created_at: u64,
    /// 来源应用的稳定标识（macOS bundle id / .app 路径，Windows、Linux 可执行文件路径）。
    /// 历史角标据此取图标，应用退出后仍有效。旧记录没有这一项，缺省 None，不显示角标。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) app_id: Option<String>,
}

/// 默认把快照放到用户能在资源管理器里直接看到的「图片/Snapshot」；
/// 开发态隔离到各自的应用开发数据目录，不与正式版共用历史。
pub(crate) fn default_history_dir_for_mode(
    app_data_snapshots: &Path,
    dev_isolated: bool,
) -> PathBuf {
    if dev_isolated {
        return app_data_snapshots.to_path_buf();
    }
    default_history_dir(app_data_snapshots)
}

pub(crate) fn default_history_dir(app_data_snapshots: &Path) -> PathBuf {
    dirs::picture_dir()
        .map(|pictures| pictures.join(crate::MEDIA_FOLDER))
        .unwrap_or_else(|| app_data_snapshots.to_path_buf())
}

/// 历史落盘目录：优先用户配置的 save_dir，否则用默认的用户图片目录。
pub(crate) fn history_dir(state: &AppState) -> PathBuf {
    let configured = state.settings.lock().save_dir.trim().to_string();
    if !configured.is_empty() {
        PathBuf::from(expand_user_path(&configured))
    } else {
        state.snapshots_dir.clone()
    }
}

pub(crate) fn snapshot_index_path(state: &AppState) -> PathBuf {
    history_dir(state).join("index.json")
}

pub(crate) fn snapshot_format_parts(setting: &str) -> (ImageFormat, &'static str) {
    match setting {
        "jpeg" | "jpg" => (ImageFormat::Jpeg, "jpg"),
        "webp" => (ImageFormat::WebP, "webp"),
        _ => (ImageFormat::Png, "png"),
    }
}

pub(crate) fn mime_for_snapshot_file(file_name: &str) -> &'static str {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "image/png"
    }
}

/// 最近一次读写过的索引。列表、缩略图、媒体协议每次都要查它，图多了反复解析 JSON 很浪费；
/// 文件的修改时间或大小一变（包括在别处被改）就作废重读。
struct IndexCache {
    path: PathBuf,
    stamp: (SystemTime, u64),
    records: Vec<SnapshotRecord>,
}

static INDEX_CACHE: Mutex<Option<IndexCache>> = Mutex::new(None);

fn index_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

pub(crate) fn read_snapshot_index(path: &Path) -> Result<Vec<SnapshotRecord>, String> {
    read_index(path, None)
}

fn read_index(path: &Path, pending: Option<&str>) -> Result<Vec<SnapshotRecord>, String> {
    let stamp = index_stamp(path);
    if let (Some(stamp), Some(cache)) = (stamp, INDEX_CACHE.lock().as_ref()) {
        if cache.path == path && cache.stamp == stamp {
            return Ok(cache.records.clone());
        }
    }
    let records = recovery::load(path, pending)?;
    *INDEX_CACHE.lock() = index_stamp(path).map(|stamp| IndexCache {
        path: path.to_path_buf(),
        stamp,
        records: records.clone(),
    });
    Ok(records)
}

fn find_snapshot_record(path: &Path, id: &str) -> Result<Option<SnapshotRecord>, String> {
    let stamp = index_stamp(path);
    if let (Some(stamp), Some(cache)) = (stamp, INDEX_CACHE.lock().as_ref()) {
        if cache.path == path && cache.stamp == stamp {
            return Ok(cache.records.iter().find(|item| item.id == id).cloned());
        }
    }
    let records = read_snapshot_index(path)?;
    Ok(records.into_iter().find(|item| item.id == id))
}

pub(crate) fn write_snapshot_index(path: &Path, records: &[SnapshotRecord]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let result = write_json_atomic(path, records);
    *INDEX_CACHE.lock() = match (&result, index_stamp(path)) {
        (Ok(()), Some(stamp)) => Some(IndexCache {
            path: path.to_path_buf(),
            stamp,
            records: records.to_vec(),
        }),
        _ => None,
    };
    result
}

/// 把截图落盘并登记进历史索引。
/// 这里失败不该影响"已复制到剪贴板"这件事，所以调用方只记录不中断。
pub(crate) fn store_snapshot_traced(
    app: &AppHandle,
    state: &AppState,
    image: &RgbaImage,
    app_name: &str,
    app_id: Option<String>,
    trace: &CaptureTrace,
) -> Result<SnapshotRecord, String> {
    let dir = history_dir(state);
    let record = write_snapshot_file(state, &dir, image, app_name, app_id, Input::Capture(trace))?;
    let _ = write_thumbnail(state, &record.id, image, Some(trace));
    let index_path = dir.join("index.json");
    {
        let _guard = state.snapshot_index_lock.lock();
        let result = read_index(&index_path, Some(&record.file_name)).and_then(|mut records| {
            // Recovery in another reader may already have picked up this file during encoding.
            records.retain(|item| item.id != record.id);
            records.insert(0, record.clone());
            write_snapshot_index(&index_path, &records)
        });
        if let Err(error) = result {
            let _ = fs::remove_file(dir.join(&record.file_name));
            remove_thumbnail_files(state, &record.id);
            return Err(error);
        }
        recognition::add(app, state, &dir, &record);
    }
    trace.mark("history_index");
    Ok(record)
}

enum Input<'a> {
    Capture(&'a CaptureTrace),
    Markup(&'a [u8]),
}

// commit_markup has already decoded this PNG. Keep the compressed pixels and
// color information. On macOS, write around WebKit's EXIF chunk without a copy.
fn canvas_png(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut chunks = data.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let mut without_exif = None;
    let mut pixels = false;
    while chunks.len() >= 12 {
        let size = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
        let rest = chunks[12..].get(size..)?;
        match &chunks[4..8] {
            b"IHDR" | b"sRGB" | b"gAMA" | b"cHRM" | b"iCCP" | b"pHYs" => {}
            // WebKitGTK records the significant bits of an 8-bit canvas.
            b"sBIT" if matches!(&chunks[8..8 + size], [8, 8, 8] | [8, 8, 8, 8]) => {}
            b"eXIf" if without_exif.is_none() => {
                without_exif = Some((&data[..data.len() - chunks.len()], rest));
            }
            b"IDAT" => pixels = true,
            b"IEND" if pixels && chunks == b"\0\0\0\0IEND\xae\x42\x60\x82" => {
                return Some(without_exif.unwrap_or((data, &[])));
            }
            // Flatten animation frames and discard text, unknown chunks or trailing data.
            _ => return None,
        }
        chunks = rest;
    }
    None
}

fn write_pixels(
    image: &RgbaImage,
    path: &Path,
    format: ImageFormat,
    input: Input<'_>,
) -> Result<(), String> {
    match input {
        Input::Markup(bytes) if format == ImageFormat::Png => {
            if let Some((first, rest)) = canvas_png(bytes) {
                use std::io::Write;
                return fs::File::create(path)
                    .and_then(|mut file| {
                        file.write_all(first)?;
                        file.write_all(rest)
                    })
                    .map_err(|error| error.to_string());
            }
        }
        Input::Capture(trace) if trace.enabled() => {
            return write_image_timed(image, path, format, trace)
        }
        _ => {}
    }
    write_image(image, path, format).map_err(|error| error.to_string())
}

fn write_snapshot_file(
    state: &AppState,
    dir: &Path,
    image: &RgbaImage,
    app_name: &str,
    app_id: Option<String>,
    input: Input<'_>,
) -> Result<SnapshotRecord, String> {
    fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let format_setting = state.settings.lock().snapshot_format.clone();
    let (format, ext) = snapshot_format_parts(&format_setting);
    let created_at = now_millis();
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let id = format!(
        "snap-{created_at}-{}",
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    );
    let file_name = format!("{id}.{ext}");
    let path = dir.join(&file_name);
    if let Err(error) = write_pixels(image, &path, format, input) {
        let _ = fs::remove_file(&path);
        return Err(format!("保存快照失败：{error}"));
    }
    let size_bytes = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
    Ok(SnapshotRecord {
        favorite: false,
        pinned: false,
        id,
        file_name,
        app_name: app_name.to_string(),
        width: image.width(),
        height: image.height(),
        size_bytes,
        created_at,
        app_id,
    })
}

fn thumbnail_path(thumbs_dir: &Path, id: &str) -> PathBuf {
    thumbs_dir.join(format!("{id}{THUMB_SUFFIX}"))
}

fn legacy_thumbnail_path(state: &AppState, id: &str) -> PathBuf {
    state.thumbs_dir.join(format!("{id}.jpg"))
}

fn remove_thumbnail_files(state: &AppState, id: &str) {
    let _ = fs::remove_file(thumbnail_path(&state.thumbs_dir, id));
    let _ = fs::remove_file(legacy_thumbnail_path(state, id));
}

pub(crate) fn encode_thumbnail_jpeg(image: &image::RgbImage) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, THUMB_JPEG_QUALITY);
    encoder
        .encode_image(image)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

/// 按原比例缩到适配高分屏的尺寸（超宽的再按宽度封顶），以高质量 JPEG 存盘。
/// 历史页一屏几十张，原图动辄几 MB，直接当缩略图用会让滚动发卡。
fn write_thumbnail(
    state: &AppState,
    id: &str,
    image: &RgbaImage,
    trace: Option<&CaptureTrace>,
) -> Result<Vec<u8>, String> {
    let rgb = make_thumbnail(image);
    let bytes = encode_thumbnail_jpeg(&rgb)?;
    write_cache_atomic(&thumbnail_path(&state.thumbs_dir, id), &bytes)?;
    let _ = fs::remove_file(legacy_thumbnail_path(state, id));
    if let Some(trace) = trace {
        trace.mark("thumbnail");
    }
    Ok(bytes)
}

pub(crate) fn make_thumbnail(image: &RgbaImage) -> image::RgbImage {
    let (width, height) = thumbnail_size(image.width(), image.height());
    image::imageops::thumbnail(image, width, height).convert()
}

fn thumbnail_size(width: u32, height: u32) -> (u32, u32) {
    let width = width.max(1);
    let height = height.max(1);
    if height <= THUMB_HEIGHT && width <= THUMB_MAX_WIDTH {
        return (width, height);
    }
    let by_height = THUMB_HEIGHT as f64 / height as f64;
    let by_width = THUMB_MAX_WIDTH as f64 / width as f64;
    let scale = by_height.min(by_width);
    (
        ((width as f64 * scale).round() as u32).max(1),
        ((height as f64 * scale).round() as u32).max(1),
    )
}

/// 按格式写盘。JPEG 不支持 alpha，要先转成 RGB；PNG / WebP 直接写 RGBA。
pub(crate) fn write_image(
    image: &RgbaImage,
    path: &Path,
    format: ImageFormat,
) -> image::ImageResult<()> {
    if format == ImageFormat::Jpeg {
        let rgb: image::RgbImage = image.convert();
        rgb.save_with_format(path, format)
    } else {
        image.save_with_format(path, format)
    }
}

/// 截图历史路径专用：把编码和落盘拆开计时。仍使用 image crate 的原编码器，
/// 输出格式不变；增加的临时缓冲在写完后立即释放。
fn write_image_timed(
    image: &RgbaImage,
    path: &Path,
    format: ImageFormat,
    trace: &CaptureTrace,
) -> Result<(), String> {
    let bytes = encode_snapshot(image, format)?;
    trace.mark("snapshot_encode");
    fs::write(path, bytes).map_err(|error| error.to_string())?;
    trace.mark("snapshot_write");
    Ok(())
}

fn encode_snapshot(image: &RgbaImage, format: ImageFormat) -> Result<Vec<u8>, String> {
    let mut bytes = Cursor::new(Vec::new());
    if format == ImageFormat::Jpeg {
        let rgb: image::RgbImage = image.convert();
        rgb.write_to(&mut bytes, format)
            .map_err(|error| error.to_string())?;
    } else {
        image
            .write_to(&mut bytes, format)
            .map_err(|error| error.to_string())?;
    }
    Ok(bytes.into_inner())
}

/// 展开 `~/…`；其它路径原样返回。
pub(crate) fn expand_user_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest).to_string_lossy().into_owned();
        }
    }
    if trimmed == "~" {
        if let Some(home) = dirs::home_dir() {
            return home.to_string_lossy().into_owned();
        }
    }
    trimmed.to_string()
}

#[tauri::command]
pub(crate) fn open_snapshots_dir(state: State<'_, AppState>) -> Result<String, String> {
    let path = history_dir(&state);
    fs::create_dir_all(&path).map_err(|error| format!("无法创建快照目录：{error}"))?;

    os::open_folder(&path)?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
pub(crate) fn get_snapshot_dir(state: State<'_, AppState>) -> String {
    history_dir(&state).to_string_lossy().to_string()
}

#[tauri::command]
pub(crate) async fn list_snapshots(app: AppHandle) -> Result<Vec<SnapshotRecord>, String> {
    on_worker(app, |_app, state| list_snapshots_now(state)).await
}

fn list_snapshots_now(state: &AppState) -> Result<Vec<SnapshotRecord>, String> {
    let dir = history_dir(state);
    let index_path = dir.join("index.json");
    let _guard = state.snapshot_index_lock.lock();
    let records = read_snapshot_index(&index_path)?;
    // 文件被手动删掉的条目顺手从索引里剔除并清理孤立缩略图；同时自动纠偏早期版本误写成上一个前台应用的 appId
    let (mut alive, dropped): (Vec<_>, Vec<_>) =
        records
            .into_iter()
            .partition(|item| match fs::metadata(dir.join(&item.file_name)) {
                Ok(meta) => meta.is_file(),
                Err(err) => err.kind() != std::io::ErrorKind::NotFound,
            });
    let mut repaired = false;
    for item in &mut alive {
        let reconciled = os::reconcile_app_id(&item.app_name, item.app_id.as_deref());
        if reconciled != item.app_id {
            item.app_id = reconciled;
            repaired = true;
        }
    }
    if !dropped.is_empty() || repaired {
        write_snapshot_index(&index_path, &alive)?;
    }
    for item in &dropped {
        recognition::forget(state, &dir, &item.id);
        remove_thumbnail_files(state, &item.id);
    }
    Ok(alive)
}

pub(crate) fn find_record(state: &AppState, id: &str) -> Result<SnapshotRecord, String> {
    let index_path = snapshot_index_path(state);
    let _guard = state.snapshot_index_lock.lock();
    find_snapshot_record(&index_path, id)?.ok_or_else(|| "找不到这条快照".to_string())
}

/// 按 id 读出一张快照的文件字节与类型（媒体协议用）。
pub(crate) fn read_snapshot(state: &AppState, id: &str) -> Result<(&'static str, Vec<u8>), String> {
    let record = find_record(state, id)?;
    let bytes = fs::read(history_dir(state).join(&record.file_name))
        .map_err(|_| "快照文件已被移动或删除".to_string())?;
    Ok((mime_for_snapshot_file(&record.file_name), bytes))
}

/// 读缩略图；老快照没有缩略图时按原图现做一张存下来。
pub(crate) fn read_thumbnail(state: &AppState, id: &str) -> Result<Vec<u8>, String> {
    // 先在索引里找到这条再拼路径：地址里的 id 是外来的，不能拿它去碰任意文件
    let record = find_record(state, id)?;
    let path = thumbnail_path(&state.thumbs_dir, &record.id);
    if let Ok(bytes) = fs::read(&path) {
        return Ok(bytes);
    }
    let image = image::open(history_dir(state).join(&record.file_name))
        .map_err(|_| "快照文件已被移动或删除".to_string())?
        .to_rgba8();
    write_thumbnail(state, id, &image, None)
}

#[tauri::command]
pub(crate) async fn delete_snapshots(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    on_worker(app, move |app, state| delete_snapshots_now(app, state, ids)).await
}

fn partition_snapshots(
    records: Vec<SnapshotRecord>,
    ids: &[String],
) -> (Vec<SnapshotRecord>, Vec<SnapshotRecord>) {
    let selected: HashSet<_> = ids.iter().collect();
    records
        .into_iter()
        .partition(|item| selected.contains(&item.id))
}

fn delete_snapshots_now(app: &AppHandle, state: &AppState, ids: Vec<String>) -> Result<(), String> {
    let dir = history_dir(state);
    let index_path = dir.join("index.json");
    let _trash_guard = state.trash_lock.lock();
    let _guard = state.snapshot_index_lock.lock();
    let (removed, kept) = partition_snapshots(read_snapshot_index(&index_path)?, &ids);
    update_snapshot_history(&state.trash_dir, &state.thumbs_dir, &dir, &removed, &kept)?;
    if !removed.is_empty() {
        let _ = app.emit("trash-added", ());
    }
    for record in removed {
        overlay::dismiss_pin(app, &record.id);
        recognition::forget(state, &dir, &record.id);
        remove_thumbnail_files(state, &record.id);
    }
    let _ = app.emit("snapshots-changed", ());
    Ok(())
}

fn update_snapshot_history(
    trash_dir: &Path,
    thumbs_dir: &Path,
    directory: &Path,
    removed: &[SnapshotRecord],
    kept: &[SnapshotRecord],
) -> Result<(), String> {
    let mut archived = Vec::new();
    let result = (|| {
        for record in removed {
            let source = trash::checked_file(directory, &record.file_name)?;
            let entry = trash::archive(trash_dir, &source, TrashMedia::Snapshot(record.clone()))?;
            archived.push((source, entry));
        }
        write_snapshot_index(&directory.join("index.json"), kept)
    })();
    if let Err(error) = result {
        return Err(trash::rollback_archive(trash_dir, archived, error));
    }
    // 索引提交成功后再移动缓存，回滚时原图和缩略图仍在同一侧。
    for (record, (_, entry)) in removed.iter().zip(archived) {
        let source = thumbnail_path(thumbs_dir, &record.id);
        if source.parent() == Some(thumbs_dir) {
            trash::reuse_thumbnail(trash_dir, &entry, &source);
        }
    }
    Ok(())
}

pub(crate) fn restore_snapshot(
    state: &AppState,
    entry: &TrashEntry,
    record: &SnapshotRecord,
) -> Result<(), String> {
    let dir = history_dir(state);
    let index = dir.join("index.json");
    let _guard = state.snapshot_index_lock.lock();
    let before = read_snapshot_index(&index)?;
    let destination = trash::checked_file(&dir, &record.file_name)?;
    if before
        .iter()
        .any(|item| item.id == record.id && dir.join(&item.file_name).is_file())
    {
        return Err("目标文件已存在，无法恢复".into());
    }
    trash::copy_out(&state.trash_dir, entry, &destination)?;
    let mut records = before.clone();
    records.retain(|item| item.id != record.id);
    records.push(record.clone());
    records.sort_by_key(|item| std::cmp::Reverse(item.created_at));
    if let Err(error) = write_snapshot_index(&index, &records) {
        let _ = fs::remove_file(destination);
        return Err(error);
    }
    if let Err(error) = trash::discard(&state.trash_dir, entry) {
        if write_snapshot_index(&index, &before).is_ok() {
            let _ = fs::remove_file(destination);
        }
        return Err(error);
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct SnapshotSource {
    pub(crate) directory: PathBuf,
    pub(crate) record: SnapshotRecord,
}

pub(crate) fn replace_snapshot(
    state: &AppState,
    source: &SnapshotSource,
    image: &RgbaImage,
    png: &[u8],
) -> Result<SnapshotRecord, String> {
    let dir = &source.directory;
    let index = dir.join("index.json");
    let _trash_guard = state.trash_lock.lock();
    let _guard = state.snapshot_index_lock.lock();
    let mut records = read_snapshot_index(&index)?;
    let position = records
        .iter()
        .position(|record| {
            record.id == source.record.id && record.file_name == source.record.file_name
        })
        .ok_or("原图已不在历史记录中，请重新打开标注")?;
    let original = records[position].clone();
    let mut edited = write_snapshot_file(
        state,
        dir,
        image,
        &source.record.app_name,
        source.record.app_id.clone(),
        Input::Markup(png),
    )?;
    edited.created_at = original.created_at;
    edited.favorite = original.favorite;
    edited.pinned = original.pinned;
    records[position] = edited.clone();
    let result = update_snapshot_history(
        &state.trash_dir,
        &state.thumbs_dir,
        dir,
        std::slice::from_ref(&original),
        &records,
    );
    if let Err(error) = result {
        let _ = fs::remove_file(dir.join(&edited.file_name));
        return Err(error);
    }
    recognition::forget(state, dir, &original.id);
    remove_thumbnail_files(state, &original.id);
    let _ = write_thumbnail(state, &edited.id, image, None);
    Ok(edited)
}

pub(crate) async fn latest(app: AppHandle) -> Result<String, String> {
    on_worker(app, |_, state| {
        let dir = history_dir(state);
        let _guard = state.snapshot_index_lock.lock();
        read_snapshot_index(&dir.join("index.json"))?
            .into_iter()
            .find(|r| dir.join(&r.file_name).is_file())
            .map(|r| r.id)
            .ok_or_else(|| "请先截一张图".to_string())
    })
    .await
}

#[tauri::command]
pub(crate) async fn annotate_snapshot(
    app: AppHandle,
    id: String,
    replacing: Option<u64>,
) -> Result<(), String> {
    on_worker(app, move |app, state| {
        let directory = history_dir(state);
        let record = {
            let _guard = state.snapshot_index_lock.lock();
            find_snapshot_record(&directory.join("index.json"), &id)?.ok_or("找不到这条快照")?
        };
        if !trash::checked_file(&directory, &record.file_name)?.is_file() {
            return Err("快照文件已被移动或删除".into());
        }
        capture::open_annotate_window(app, state, SnapshotSource { directory, record }, replacing)
    })
    .await
}

/// 把历史里的一张重新放回剪贴板，内容一直保留到用户复制别的东西
#[tauri::command]
pub(crate) async fn copy_snapshot(app: AppHandle, id: String) -> Result<String, String> {
    on_worker(app, move |_app, state| copy_snapshot_now(state, id)).await
}

fn copy_snapshot_now(state: &AppState, id: String) -> Result<String, String> {
    let record = find_record(state, &id)?;
    let image = image::open(history_dir(state).join(&record.file_name))
        .map_err(|_| "快照文件已被移动或删除".to_string())?
        .to_rgba8();
    clipboard::copy_snapshot_to_clipboard(&image)?;
    if interface_is_english() {
        Ok(format!("Copied {}.", record.app_name))
    } else {
        Ok(format!("已复制 {}", record.app_name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_reuses_flat_png_and_respects_other_formats_and_transparency() {
        use image::{
            codecs::png::{CompressionType, FilterType, PngEncoder},
            ImageEncoder,
        };
        let dir = std::env::temp_dir().join(format!(
            "snapshot-markup-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir(&dir).unwrap();
        let image = RgbaImage::from_fn(120, 72, |x, y| {
            if x > 60 {
                image::Rgba([0, 0, 0, 255])
            } else {
                image::Rgba([x as u8, y as u8, 203, (x * 4) as u8])
            }
        });
        let mut png = Vec::new();
        PngEncoder::new_with_quality(&mut png, CompressionType::Best, FilterType::Paeth)
            .write_image(
                &image,
                image.width(),
                image.height(),
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        assert!(canvas_png(&png).is_some());
        // WebKitGTK 2.52 emits these two chunks right after IHDR.
        png.splice(
            33..33,
            *b"\0\0\0\x04sBIT\x08\x08\x08\x08\x7c\x08\x64\x88\0\0\0\x01sRGB\0\xae\xce\x1c\xe9",
        );
        let decoded = image::load_from_memory_with_format(&png, ImageFormat::Png)
            .unwrap()
            .into_rgba8();
        assert!(canvas_png(&png).is_some());
        assert_ne!(png, encode_snapshot(&image, ImageFormat::Png).unwrap());
        for format in [ImageFormat::Png, ImageFormat::WebP, ImageFormat::Jpeg] {
            let path = dir.join("edited");
            write_pixels(&decoded, &path, format, Input::Markup(&png)).unwrap();
            let bytes = fs::read(path).unwrap();
            assert_eq!(image::guess_format(&bytes).unwrap(), format);
            if format == ImageFormat::Png {
                assert_eq!(bytes, png);
            }
            let loaded = image::load_from_memory(&bytes).unwrap().into_rgba8();
            assert_eq!(loaded.dimensions(), image.dimensions());
            if format != ImageFormat::Jpeg {
                assert_eq!(loaded, image);
            }
        }
        let path = dir.join("clean.png");
        let mut exif = png.clone();
        exif.splice(
            33..33,
            *b"\0\0\0\x0eeXIfII*\0\x08\0\0\0\0\0\0\0\0\0\x6f\xca\x5c\x47",
        );
        let decoded = image::load_from_memory_with_format(&exif, ImageFormat::Png)
            .unwrap()
            .into_rgba8();
        write_pixels(&decoded, &path, ImageFormat::Png, Input::Markup(&exif)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), png);
        let mut extra = png.clone();
        extra.extend_from_slice(b"private data");
        let mut metadata = png.clone();
        metadata.splice(33..33, *b"\0\0\0\0tEXt\0\0\0\0");
        for bytes in [extra.as_slice(), metadata.as_slice(), &png[..png.len() - 1]] {
            assert!(canvas_png(bytes).is_none());
            write_pixels(&decoded, &path, ImageFormat::Png, Input::Markup(bytes)).unwrap();
            assert_eq!(
                fs::read(&path).unwrap(),
                encode_snapshot(&image, ImageFormat::Png).unwrap()
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replacement_keeps_edited_image_in_history_and_archives_original_bytes() {
        check_history_replacement(false);
    }

    #[test]
    fn index_failure_restores_original_bytes_to_history_folder() {
        check_history_replacement(true);
    }

    fn check_history_replacement(fail_index_write: bool) {
        let root = std::env::temp_dir().join(format!(
            "snapshot-history-replacement-{}-{}-{fail_index_write}",
            std::process::id(),
            now_millis()
        ));
        let history = root.join("history");
        let trash_dir = root.join("trash");
        let thumbs = root.join("thumbs");
        fs::create_dir_all(&thumbs).unwrap();
        let thumb = thumbnail_path(&thumbs, "original");
        fs::write(&thumb, b"cached thumbnail").unwrap();
        fs::create_dir_all(&history).unwrap();
        let index = history.join("index.json");
        let original = SnapshotRecord {
            id: "original".into(),
            file_name: "original.png".into(),
            app_name: "Example".into(),
            width: 200,
            height: 100,
            size_bytes: 8,
            created_at: 1,
            favorite: false,
            pinned: false,
            app_id: None,
        };
        let edited = SnapshotRecord {
            id: "edited".into(),
            file_name: "edited.png".into(),
            width: 80,
            height: 40,
            ..original.clone()
        };
        let original_path = history.join(&original.file_name);
        let edited_path = history.join(&edited.file_name);
        fs::write(&original_path, b"original").unwrap();
        fs::write(&edited_path, b"edited").unwrap();
        if fail_index_write {
            fs::create_dir(&index).unwrap();
        } else {
            write_snapshot_index(&index, std::slice::from_ref(&original)).unwrap();
        }

        let result = update_snapshot_history(&trash_dir, &thumbs, &history, &[original], &[edited]);
        if fail_index_write {
            assert!(result.is_err());
            assert_eq!(fs::read(&original_path).unwrap(), b"original");
            assert_eq!(fs::read(&thumb).unwrap(), b"cached thumbnail");
            assert_eq!(fs::read_dir(&trash_dir).unwrap().count(), 0);
        } else {
            result.unwrap();
            let archived = fs::read_dir(&trash_dir)
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path();
            assert_eq!(fs::read(archived.join("file")).unwrap(), b"original");
            assert_eq!(
                fs::read(archived.join("thumb.jpg")).unwrap(),
                b"cached thumbnail"
            );
            assert!(!thumb.exists());
            assert!(!original_path.exists());
            let active = read_snapshot_index(&index).unwrap();
            assert_eq!(active.len(), 1);
            assert_eq!(
                (active[0].id.as_str(), active[0].width, active[0].height),
                ("edited", 80, 40)
            );
            assert_eq!(fs::read(&edited_path).unwrap(), b"edited");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn expand_user_path_keeps_absolute_and_expands_tilde() {
        assert_eq!(expand_user_path("/tmp/out"), "/tmp/out");
        assert_eq!(expand_user_path("  /tmp/out  "), "/tmp/out");
        if let Some(home) = dirs::home_dir() {
            let expected = home.join("Videos").to_string_lossy().into_owned();
            assert_eq!(expand_user_path("~/Videos"), expected);
        }
    }

    #[test]
    fn snapshot_record_reads_old_json_without_app_id() {
        // 升级前的索引没有 appId 这一项：缺省 None，不显示角标，其余字段照常读
        let old = r#"{
            "id": "snap-1", "fileName": "snap-1.png", "appName": "Codex",
            "width": 10, "height": 10, "sizeBytes": 5, "createdAt": 1
        }"#;
        let record: SnapshotRecord = serde_json::from_str(old).unwrap();
        assert_eq!(record.app_id, None);
        assert_eq!(record.app_name, "Codex");

        // 新记录带上稳定标识，序列化/反序列化往返不丢；None 不写进 JSON
        let mut fresh = record.clone();
        fresh.app_id = Some("/usr/bin/codex".into());
        let json = serde_json::to_string(&fresh).unwrap();
        assert!(json.contains("\"appId\":\"/usr/bin/codex\""));
        let back: SnapshotRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(back.app_id.as_deref(), Some("/usr/bin/codex"));
        assert!(!serde_json::to_string(&record).unwrap().contains("appId"));
    }

    #[test]
    fn snapshot_format_parts_map_ui_tokens() {
        assert_eq!(snapshot_format_parts("png"), (ImageFormat::Png, "png"));
        assert_eq!(snapshot_format_parts("jpeg"), (ImageFormat::Jpeg, "jpg"));
        assert_eq!(snapshot_format_parts("webp"), (ImageFormat::WebP, "webp"));
        assert_eq!(mime_for_snapshot_file("a.JPG"), "image/jpeg");
        assert_eq!(mime_for_snapshot_file("a.webp"), "image/webp");
        assert_eq!(mime_for_snapshot_file("a.png"), "image/png");
    }

    #[test]
    fn thumbnails_keep_the_aspect_ratio() {
        assert_eq!(thumbnail_size(1920, 1080), (1067, 600));
        // 滚动长截图又窄又长：高度封顶，宽度跟着比例走
        assert_eq!(thumbnail_size(1280, 6400), (120, 600));
        // 超宽屏按宽度封顶
        assert_eq!(thumbnail_size(10000, 1000), (1600, 160));
        // 本来就小的不放大
        assert_eq!(thumbnail_size(120, 90), (120, 90));

        let sample = RgbaImage::from_pixel(32, 24, image::Rgba([24, 96, 200, 255]));
        let bytes = encode_thumbnail_jpeg(&make_thumbnail(&sample)).unwrap();
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (32, 24));
    }

    #[test]
    fn write_image_round_trips_every_supported_format() {
        let image = RgbaImage::from_pixel(3, 2, image::Rgba([200, 100, 50, 128]));
        for (format, ext) in [
            (ImageFormat::Png, "png"),
            (ImageFormat::Jpeg, "jpg"),
            (ImageFormat::WebP, "webp"),
        ] {
            let path = std::env::temp_dir().join(format!("snapshot-write-image-test.{ext}"));
            write_image(&image, &path, format).expect("写盘失败");
            let decoded = image::open(&path).expect("写出的文件应能读回");
            assert_eq!((decoded.width(), decoded.height()), (3, 2), "{ext}");
            let _ = fs::remove_file(&path);
        }
    }

    #[test]
    fn timed_image_write_round_trips_every_supported_format() {
        let image = RgbaImage::from_pixel(3, 2, image::Rgba([200, 100, 50, 128]));
        let trace = CaptureTrace::start();
        for (format, ext) in [
            (ImageFormat::Png, "png"),
            (ImageFormat::Jpeg, "jpg"),
            (ImageFormat::WebP, "webp"),
        ] {
            let path = std::env::temp_dir().join(format!("snapshot-timed-image-test.{ext}"));
            write_image_timed(&image, &path, format, &trace).expect("写盘失败");
            let decoded = image::open(&path).expect("写出的文件应能读回");
            assert_eq!((decoded.width(), decoded.height()), (3, 2), "{ext}");
            let _ = fs::remove_file(&path);
        }
    }

    #[test]
    fn default_history_uses_pictures_when_available() {
        let fallback = std::env::temp_dir().join("snapshot-app-data");
        let resolved = default_history_dir(&fallback);
        if let Some(pictures) = dirs::picture_dir() {
            assert_eq!(resolved, pictures.join(crate::MEDIA_FOLDER));
        } else {
            assert_eq!(resolved, fallback);
        }
        assert_eq!(default_history_dir_for_mode(&fallback, true), fallback);
        assert_eq!(default_history_dir_for_mode(&fallback, false), resolved);
    }

    #[test]
    fn corrupt_index_falls_back_to_the_last_valid_backup() {
        let root = std::env::temp_dir().join(format!(
            "snapshot-index-recovery-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let path = root.join("index.json");
        let record = |id: &str, created_at: u64| SnapshotRecord {
            id: id.into(),
            file_name: format!("{id}.png"),
            app_name: id.into(),
            width: 10,
            height: 10,
            size_bytes: 5,
            created_at,
            favorite: false,
            pinned: false,
            app_id: None,
        };
        write_snapshot_index(&path, &[record("first", 1)]).unwrap();
        write_snapshot_index(&path, &[record("second", 2)]).unwrap();
        write_snapshot_index(&path, &[record("third", 3)]).unwrap();
        fs::write(&path, b"{").unwrap();

        fs::write(root.join("second.png"), b"second").unwrap();
        let recovered = read_snapshot_index(&path).unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].id, "second");
        let _ = fs::remove_dir_all(root);
    }
}
