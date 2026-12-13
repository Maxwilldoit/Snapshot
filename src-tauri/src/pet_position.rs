//! Keep native move events independent of settings serialization and disk sync.
//! Only the latest position is saved, after movement has been quiet for 350 ms.

use crate::settings::{PetDisplay, PetPosition};
use parking_lot::Mutex;
use std::time::{Duration, Instant};
use tauri::{PhysicalPosition, PhysicalSize};

const QUIET: Duration = Duration::from_millis(350);

#[derive(Default)]
pub(crate) struct PositionPersistence {
    pending: Mutex<Pending>,
}

#[derive(Default)]
struct Pending {
    latest: Option<(PetPosition, Instant)>,
    revision: u64,
    running: bool,
}

pub(crate) enum NextSave {
    Wait(Duration),
    Save {
        position: PetPosition,
        revision: u64,
    },
}

impl PositionPersistence {
    /// Returns true only when the caller needs to start a worker. This short
    /// lock never guards I/O or the application's settings lock.
    pub(crate) fn record(&self, position: PetPosition, now: Instant) -> bool {
        let mut pending = self.pending.lock();
        pending.latest = Some((position, now));
        pending.revision = pending.revision.wrapping_add(1);
        let start = !pending.running;
        pending.running = true;
        start
    }

    /// Copy a quiet position, then release the queue before acquiring settings
    /// or saving. New moves must remain writable even during a slow fsync.
    pub(crate) fn next(&self, now: Instant) -> NextSave {
        let pending = self.pending.lock();
        let (position, moved_at) = pending.latest.as_ref().expect("worker needs a position");
        let elapsed = now.saturating_duration_since(*moved_at);
        if elapsed < QUIET {
            NextSave::Wait(QUIET - elapsed)
        } else {
            NextSave::Save {
                position: position.clone(),
                revision: pending.revision,
            }
        }
    }

    pub(crate) fn is_current(&self, revision: u64) -> bool {
        self.pending.lock().revision == revision
    }

    /// Atomically finish or keep the worker for a move received while saving.
    /// Recording just after this returns true starts a fresh worker instead.
    pub(crate) fn complete(&self, revision: u64) -> bool {
        let mut pending = self.pending.lock();
        if revision != pending.revision {
            return false;
        }
        pending.running = false;
        true
    }
}

/// 桌宠窗口左上角的 y 上限：窗口底边最多贴到工作区底边，也就是任务栏上沿。
fn pet_top_limit(work_area_bottom: i32, window_height: i32) -> i32 {
    work_area_bottom.saturating_sub(window_height.max(0))
}

/// 前端按显示器短边缩放；每个素材的 baseScale 只在 localStorage 中，取其上限 200%。
/// 输入和结果均为物理像素，不再乘显示器的 DPI 缩放系数。
fn max_pet_side(monitor_size: PhysicalSize<u32>, pet_scale: u32) -> i64 {
    (f64::from(monitor_size.width.min(monitor_size.height))
        * 0.19
        * (f64::from(pet_scale) / 100.0)
        * 2.0)
        .ceil() as i64
}

fn can_restore_pet_position(
    saved: &PetPosition,
    monitor_origin: PhysicalPosition<i32>,
    monitor_size: PhysicalSize<u32>,
    window_height: i32,
    pet_scale: u32,
) -> bool {
    // 横向只要求保守最大方窗与屏幕相交，允许可见 body 贴边时透明外圈在屏幕外。
    // 纵向仍要求初始窗口完全在屏幕内；宽整数也避免旧配置的极端坐标相加溢出。
    let x = i64::from(saved.x);
    let y = i64::from(saved.y);
    let left = i64::from(monitor_origin.x);
    let top = i64::from(monitor_origin.y);
    x < left + i64::from(monitor_size.width)
        && x + max_pet_side(monitor_size, pet_scale) > left
        && y >= top
        && y + i64::from(window_height) <= top + i64::from(monitor_size.height)
}

#[derive(Clone)]
struct PetMonitorGeometry {
    name: Option<String>,
    origin: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    work_origin: PhysicalPosition<i32>,
    work_size: PhysicalSize<u32>,
    scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InitialPetPlacement {
    pub(crate) physical_position: PhysicalPosition<i32>,
    pub(crate) physical_size: PhysicalSize<u32>,
    pub(crate) logical_position: tauri::LogicalPosition<f64>,
}

fn resolve_initial_pet_placement(
    saved: Option<&PetPosition>,
    monitors: &[PetMonitorGeometry],
    primary_index: Option<usize>,
    logical_size: (f64, f64),
    pet_scale: u32,
) -> Option<InitialPetPlacement> {
    let (logical_width, logical_height) = logical_size;
    let build = |x: i32, y: i32, scale: f64| {
        let scale = scale.max(0.1);
        let physical_position = PhysicalPosition::new(x, y);
        let physical_size = PhysicalSize::new(
            (logical_width * scale).round().max(1.0) as u32,
            (logical_height * scale).round().max(1.0) as u32,
        );
        let logical_position = physical_position.to_logical::<f64>(scale);
        InitialPetPlacement {
            physical_position,
            physical_size,
            logical_position,
        }
    };
    let restore = |monitor: &PetMonitorGeometry, point: &PetPosition| {
        let scale = monitor.scale.max(0.1);
        let height = (logical_height * scale).round().max(1.0) as i32;
        if !can_restore_pet_position(point, monitor.origin, monitor.size, height, pet_scale) {
            return None;
        }
        let bottom = monitor
            .work_origin
            .y
            .saturating_add_unsigned(monitor.work_size.height);
        Some(build(
            point.x,
            point.y.min(pet_top_limit(bottom, height)),
            scale,
        ))
    };
    if let Some(saved) = saved {
        if let Some(display) = &saved.display {
            if let Some(target) = display.locate(monitors) {
                let mut point = display.reproject(saved, target);
                // A smaller resolution can make a previously valid bottom
                // position overflow even after scaling the screen offset.
                let height = (logical_height * target.scale).round().max(1.0) as i32;
                let bottom = target
                    .work_origin
                    .y
                    .saturating_add_unsigned(target.work_size.height);
                point.y = point
                    .y
                    .min(pet_top_limit(bottom, height))
                    .max(target.work_origin.y);
                if let Some(placement) = restore(target, &point) {
                    return Some(placement);
                }
            }
        } else {
            // Absolute coordinates alone may fit several displays. Prefer an
            // on-screen origin, then the primary, independent of enumeration.
            let candidate = monitors
                .iter()
                .enumerate()
                .filter_map(|(i, monitor)| {
                    let point = restore(monitor, saved)?;
                    let priority = (
                        saved.x < monitor.origin.x,
                        Some(i) != primary_index,
                        monitor.origin.x,
                        monitor.origin.y,
                        monitor.size.width,
                        monitor.size.height,
                    );
                    Some((priority, point))
                })
                .min_by_key(|(priority, _)| *priority);
            if let Some((_, point)) = candidate {
                return Some(point);
            }
        }
    }
    let primary = monitors.get(primary_index?)?;
    let scale = primary.scale.max(0.1);
    let width = (logical_width * scale).round().max(1.0) as i32;
    let height = (logical_height * scale).round().max(1.0) as i32;
    let x = primary.origin.x + primary.size.width as i32 - width - 32;
    let y = primary.origin.y + (primary.size.height as i32 - height) / 2;
    Some(build(x, y, scale))
}

impl PetPosition {
    pub(crate) fn new(x: i32, y: i32) -> Self {
        Self {
            x,
            y,
            display: None,
        }
    }

    pub(crate) fn remember_display(&mut self, window: &tauri::WebviewWindow) {
        if let Ok(Some(monitor)) = window.current_monitor() {
            self.display = Some(PetDisplay::from(&PetMonitorGeometry::from(&monitor)));
        }
    }
}

impl From<&tauri::Monitor> for PetMonitorGeometry {
    fn from(monitor: &tauri::Monitor) -> Self {
        let area = monitor.work_area();
        Self {
            name: monitor.name().cloned(),
            origin: *monitor.position(),
            size: *monitor.size(),
            work_origin: area.position,
            work_size: area.size,
            scale: monitor.scale_factor(),
        }
    }
}

impl From<&PetMonitorGeometry> for PetDisplay {
    fn from(monitor: &PetMonitorGeometry) -> Self {
        Self {
            name: monitor.name.clone(),
            left: monitor.origin.x,
            top: monitor.origin.y,
            width: monitor.size.width,
            height: monitor.size.height,
        }
    }
}

impl PetDisplay {
    fn locate<'a>(&self, monitors: &'a [PetMonitorGeometry]) -> Option<&'a PetMonitorGeometry> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        // Display names can be absent or shared by identical models.
        monitors
            .iter()
            .filter(|m| {
                if let Some(name) = self.name.as_ref().filter(|name| !name.is_empty()) {
                    m.name.as_ref() == Some(name)
                } else {
                    (m.origin.x, m.origin.y) == (self.left, self.top)
                }
            })
            .min_by_key(|m| {
                let distance = u64::from(m.origin.x.abs_diff(self.left))
                    + u64::from(m.origin.y.abs_diff(self.top));
                (
                    distance,
                    m.size.width != self.width || m.size.height != self.height,
                    m.origin.x,
                    m.origin.y,
                    m.size.width,
                    m.size.height,
                )
            })
    }

    // The saved display bounds turn the original physical point into a
    // display-relative fraction, also when the desktop or scale has changed.
    fn reproject(&self, saved: &PetPosition, monitor: &PetMonitorGeometry) -> PetPosition {
        let axis = |p: i32, start: i32, len: u32, origin: i32, size: u32| {
            let fraction = (f64::from(p) - f64::from(start)) / f64::from(len);
            (f64::from(origin) + fraction * f64::from(size)).round() as i32
        };
        PetPosition::new(
            axis(
                saved.x,
                self.left,
                self.width,
                monitor.origin.x,
                monitor.size.width,
            ),
            axis(
                saved.y,
                self.top,
                self.height,
                monitor.origin.y,
                monitor.size.height,
            ),
        )
    }
}

pub(crate) fn initial_placement(
    window: &tauri::WebviewWindow,
    saved: Option<&PetPosition>,
    pet_scale: u32,
) -> Option<InitialPetPlacement> {
    let window_scale = window.scale_factor().unwrap_or(1.0).max(0.1);
    let logical_size = window
        .outer_size()
        .ok()
        .filter(|size| size.width > 0 && size.height > 0)
        .map(|size| {
            (
                f64::from(size.width) / window_scale,
                f64::from(size.height) / window_scale,
            )
        })
        .unwrap_or((80.0, 80.0));
    let mut monitors: Vec<PetMonitorGeometry> = window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(PetMonitorGeometry::from)
        .collect();
    let primary_geom = window
        .primary_monitor()
        .ok()
        .flatten()
        .as_ref()
        .map(PetMonitorGeometry::from);
    let primary_index = primary_geom.and_then(|primary| {
        monitors
            .iter()
            .position(|m| {
                m.origin == primary.origin && m.size == primary.size && m.name == primary.name
            })
            .or_else(|| {
                monitors.push(primary);
                Some(monitors.len() - 1)
            })
    });
    resolve_initial_pet_placement(saved, &monitors, primary_index, logical_size, pet_scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Arc};

    fn position(x: i32) -> PetPosition {
        PetPosition::new(x, 200)
    }

    fn ready(queue: &PositionPersistence, now: Instant) -> (PetPosition, u64) {
        match queue.next(now) {
            NextSave::Save { position, revision } => (position, revision),
            NextSave::Wait(_) => panic!("position should be ready to save"),
        }
    }

    #[test]
    fn continuous_dragging_never_saves_until_the_last_move_is_quiet() {
        let queue = PositionPersistence::default();
        let start = Instant::now();
        assert!(queue.record(position(0), start));
        for step in 1..=100 {
            let now = start + Duration::from_millis(step * 16);
            assert!(!queue.record(position(step as i32), now));
            assert!(matches!(queue.next(now), NextSave::Wait(QUIET)));
        }
        let last_move = start + Duration::from_millis(1600);
        assert!(matches!(
            queue.next(last_move + Duration::from_millis(349)),
            NextSave::Wait(remaining) if remaining == Duration::from_millis(1)
        ));
        let (saved, revision) = ready(&queue, last_move + QUIET);
        assert_eq!((saved.x, saved.y), (100, 200));
        assert!(queue.complete(revision));
        assert!(queue.record(position(101), last_move + QUIET));
    }

    #[test]
    fn a_slow_settings_save_does_not_block_moves_or_drop_the_latest_position() {
        let queue = Arc::new(PositionPersistence::default());
        let settings = Arc::new(Mutex::new(position(0)));
        let start = Instant::now();
        queue.record(position(10), start);
        let (save_started, started) = mpsc::channel();
        let (release_save, released) = mpsc::channel();
        let worker_queue = queue.clone();
        let worker_settings = settings.clone();
        let worker = std::thread::spawn(move || {
            let (value, revision) = ready(&worker_queue, start + QUIET);
            let mut stored = worker_settings.lock();
            *stored = value;
            save_started.send(()).unwrap();
            // Simulate disk sync while the settings writer holds its lock.
            released.recv_timeout(Duration::from_secs(2)).unwrap();
            worker_queue.complete(revision)
        });
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(settings.try_lock().is_none());
        let (recorded, moved) = mpsc::channel();
        let moving_queue = queue.clone();
        let movement = std::thread::spawn(move || {
            let start_worker = moving_queue.record(position(500), start + QUIET);
            recorded.send(start_worker).unwrap();
        });
        // This would time out if a move acquired the settings/save lock.
        let result = moved.recv_timeout(Duration::from_millis(500));
        release_save.send(()).unwrap();
        assert!(!result.unwrap());
        movement.join().unwrap();
        assert!(!worker.join().unwrap());
        assert!(!queue.is_current(1));
        let (latest, revision) = ready(&queue, start + QUIET * 2);
        assert_eq!(latest.x, 500);
        assert!(queue.complete(revision));
    }

    fn monitor(name: &str, x: i32, width: u32, height: u32, scale: f64) -> PetMonitorGeometry {
        let origin = PhysicalPosition::new(x, 0);
        let size = PhysicalSize::new(width, height);
        PetMonitorGeometry {
            name: Some(name.to_owned()),
            origin,
            size,
            work_origin: origin,
            work_size: size,
            scale,
        }
    }

    fn restore(
        saved: &PetPosition,
        monitors: &[PetMonitorGeometry],
        primary: usize,
    ) -> InitialPetPlacement {
        resolve_initial_pet_placement(Some(saved), monitors, Some(primary), (80.0, 80.0), 100)
            .unwrap()
    }

    #[test]
    fn overlapping_physical_ranges_use_the_saved_screen_in_either_order() {
        let primary = monitor("Built-in", 0, 2880, 1800, 2.0);
        let external = monitor("External", 1440, 1920, 1080, 1.0);
        let mut saved = PetPosition::new(2000, 300);
        saved.display = Some(PetDisplay::from(&external));
        let json = serde_json::to_vec(&saved).unwrap();
        let saved: PetPosition = serde_json::from_slice(&json).unwrap();
        let mut screens = [primary, external];
        let placement = restore(&saved, &screens, 0);
        assert_eq!(
            placement.logical_position,
            tauri::LogicalPosition::new(2000.0, 300.0)
        );
        screens.reverse();
        assert_eq!(restore(&saved, &screens, 1), placement);

        // Two screens of the same model can have the same system name.
        screens[1].name = screens[0].name.clone();
        assert_eq!(restore(&saved, &screens, 1), placement);
    }

    #[test]
    fn restored_position_tracks_screen_rearrangement_and_scale_changes() {
        let main = monitor("Built-in", 0, 2880, 1800, 2.0);
        let old = monitor("External", 1440, 1920, 1080, 1.0);
        let moved = monitor("External", -3840, 3840, 2160, 2.0);
        let mut saved = PetPosition::new(1920, 270);
        saved.display = Some(PetDisplay::from(&old));
        let result = restore(&saved, &[main.clone(), moved], 0);
        assert_eq!(result.physical_position, PhysicalPosition::new(-2880, 540));
        assert_eq!(
            result.logical_position,
            tauri::LogicalPosition::new(-1440.0, 270.0)
        );
        let unplugged = restore(&saved, std::slice::from_ref(&main), 0);
        assert_eq!(
            unplugged.physical_position,
            PhysicalPosition::new(2688, 820)
        );
    }

    #[test]
    fn smaller_external_screen_clamps_to_its_own_work_area() {
        let primary = monitor("Built-in", 0, 2880, 1800, 2.0);
        let old = monitor("External", 1440, 3840, 2160, 1.0);
        let mut smaller = monitor("External", 1440, 1920, 1080, 1.0);
        smaller.work_size.height = 1040;
        let mut saved = PetPosition::new(2400, 2060);
        saved.display = Some(PetDisplay::from(&old));
        let restored = restore(&saved, &[primary, smaller], 0);
        assert_eq!(restored.physical_position, PhysicalPosition::new(1920, 960));
    }

    #[test]
    fn old_xy_only_positions_are_readable_and_have_a_stable_tiebreak() {
        let saved: PetPosition = serde_json::from_str(r#"{"x":2000,"y":300}"#).unwrap();
        assert!(saved.display.is_none());
        let mut screens = [
            monitor("Built-in", 0, 2880, 1800, 2.0),
            monitor("External", 1440, 1920, 1080, 1.0),
        ];
        let first = restore(&saved, &screens, 0);
        screens.reverse();
        assert_eq!(restore(&saved, &screens, 1), first);
        assert_eq!(
            first.logical_position,
            tauri::LogicalPosition::new(1000.0, 150.0)
        );
    }

    #[test]
    fn pet_bottom_stops_at_work_area_edge() {
        // 底部任务栏：工作区底边 1040，136px 高的桌宠最多把左上角放到 904。
        assert_eq!(pet_top_limit(1040, 136), 904);
        // 副屏在负坐标时同样按所在屏幕的工作区算。
        assert_eq!(pet_top_limit(-80, 200), -280);
        // 桌宠本身比工作区还高时，也优先守住底边，不让脚落到任务栏下面。
        assert_eq!(pet_top_limit(600, 900), -300);
    }

    #[test]
    fn restores_negative_pet_x_when_maximum_side_overlaps_monitor() {
        let size = PhysicalSize::new(1920, 1080);
        assert_eq!(max_pet_side(size, 100), 411);
        // 初始 80px 方窗完全在屏幕左侧，最终方窗仍可让可见 body 贴住左边。
        assert!(can_restore_pet_position(
            &PetPosition::new(-300, 400),
            PhysicalPosition::new(0, 0),
            size,
            80,
            100,
        ));
    }

    #[test]
    fn restores_pet_x_when_transparent_right_edge_is_offscreen() {
        // x 保持 1900，初始 80px 窗口的右侧超出屏幕也允许恢复。
        assert!(can_restore_pet_position(
            &PetPosition::new(1900, 400),
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(1920, 1080),
            80,
            100,
        ));
    }

    #[test]
    fn rejects_pet_positions_far_from_every_monitor() {
        let monitors = [
            (PhysicalPosition::new(0, 0), PhysicalSize::new(1920, 1080)),
            (
                PhysicalPosition::new(-2560, 0),
                PhysicalSize::new(2560, 1440),
            ),
        ];
        for (x, y) in [
            (-10000, 400),
            (10000, 400),
            (400, -10000),
            (400, 10000),
            (i32::MIN, 400),
            (i32::MAX, i32::MAX),
        ] {
            let saved = PetPosition::new(x, y);
            assert!(!monitors.iter().any(|(origin, size)| {
                can_restore_pet_position(&saved, *origin, *size, 80, 100)
            }));
        }
    }

    #[test]
    fn restores_pet_on_negative_origin_high_dpi_monitor_in_physical_pixels() {
        // 200% DPI 的 4K 屏仍使用 3840×2160 物理尺寸，不除以或再乘 DPI。
        let size = PhysicalSize::new(3840, 2160);
        assert_eq!(max_pet_side(size, 100), 821);
        assert_eq!(max_pet_side(size, 150), 1232);
        assert!(can_restore_pet_position(
            &PetPosition::new(-4800, -2000),
            PhysicalPosition::new(-3840, -2160),
            size,
            160,
            150,
        ));
    }

    #[test]
    fn pet_restore_requires_horizontal_overlap_and_keeps_vertical_safety() {
        for (x, y, expected) in [
            (-411, 400, false),
            (-410, 400, true),
            (1920, 400, false),
            (400, -1, false),
            (400, 1000, true),
            (400, 1001, false),
        ] {
            assert_eq!(
                can_restore_pet_position(
                    &PetPosition::new(x, y),
                    PhysicalPosition::new(0, 0),
                    PhysicalSize::new(1920, 1080),
                    80,
                    100,
                ),
                expected,
                "position ({x}, {y})",
            );
        }
    }

    #[test]
    fn mixed_dpi_secondary_pet_restore_uses_target_monitor_height_and_logical_position() {
        let monitors = [
            PetMonitorGeometry {
                name: None,
                origin: PhysicalPosition::new(0, 0),
                size: PhysicalSize::new(3024, 1964),
                work_origin: PhysicalPosition::new(0, 50),
                work_size: PhysicalSize::new(3024, 1814),
                scale: 2.0,
            },
            PetMonitorGeometry {
                name: None,
                origin: PhysicalPosition::new(1512, 0),
                size: PhysicalSize::new(1920, 1080),
                work_origin: PhysicalPosition::new(1512, 25),
                work_size: PhysicalSize::new(1920, 1015),
                scale: 1.0,
            },
            PetMonitorGeometry {
                name: None,
                origin: PhysicalPosition::new(-1920, 0),
                size: PhysicalSize::new(1920, 1080),
                work_origin: PhysicalPosition::new(-1920, 0),
                work_size: PhysicalSize::new(1920, 1040),
                scale: 1.0,
            },
        ];
        // Pet parked near the bottom of the 1x right secondary monitor (x = 3200, y = 1000, height = 80 -> 1000 + 80 <= 1080).
        // Using the 2x primary outer height (160) would have falsely rejected 1000 + 160 > 1080.
        let saved = PetPosition::new(3200, 1000);
        let restored =
            resolve_initial_pet_placement(Some(&saved), &monitors, Some(0), (80.0, 80.0), 100)
                .expect("应当在 1x 右副屏恢复");
        // Clamped to work-area bottom (25 + 1015 - 80 = 960), with 1x logical position (3200, 960)
        // rather than being halved by the 2x primary window scale to (1600, 480).
        assert_eq!(restored.physical_position, PhysicalPosition::new(3200, 960));
        assert_eq!(restored.physical_size, PhysicalSize::new(80, 80));
        assert_eq!(
            restored.logical_position,
            tauri::LogicalPosition::new(3200.0, 960.0)
        );

        // Negative-origin 1x left secondary monitor similarly preserves (-1200, 960) logical coords.
        let saved_left = PetPosition::new(-1200, 1000);
        let restored_left =
            resolve_initial_pet_placement(Some(&saved_left), &monitors, Some(0), (80.0, 80.0), 100)
                .expect("应当在 1x 左副屏恢复");
        assert_eq!(
            restored_left.logical_position,
            tauri::LogicalPosition::new(-1200.0, 960.0)
        );
    }
}
