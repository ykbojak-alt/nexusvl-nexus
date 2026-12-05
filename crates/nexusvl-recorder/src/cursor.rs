// Portions derived from Capptivo v1.0.4 (MIT), Copyright its authors.
// https://github.com/SECHAK-AG/capptivo — see THIRD_PARTY_NOTICES.md.
// cursor.rs in NexusVL (AGPL-3.0-or-later).

//! Cursor track capture (W-REC-R3, ARCH-wrecr3design §2).
//!
//! A 60 Hz sampler records the OS cursor position normalized to the captured
//! region, timestamped on the shared capture epoch — the data contract that
//! post-fx (zoom-follow, click pulse, cursor sprite) consumes later. Movement
//! + shape only for R3; click events are permission-gated and skipped.
//!
//! Layout is platform-independent: [`CursorTracker`] owns a sampler thread
//! (Windows impl in `backend::windows::cursor`, other platforms yield an
//! empty track — graceful per ARCH §4.3). The track is written atomically
//! (`cursor.json.tmp` → rename) next to the finished MP4.

use crate::model::Rect;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Sample cadence (ARCH: fixed 60 Hz).
const SAMPLE_HZ: f64 = 60.0;
/// Cursor-track schema version (ARCH open decision #4: version from day 1).
pub const CURSOR_TRACK_VERSION: u32 = 1;

/// Sample kind. R3 produces `Move` only; Down/Up land with the click-event
/// permission work (R3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorKind {
    Move,
    Down,
    Up,
}

/// Mouse button for `Down`/`Up` samples (R3.1 click events). Absent on
/// `Move` samples and on platforms without click capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

/// Best-effort cursor shape, mapped from the OS cursor handle where a stock
/// shape is recognizable; custom app cursors report `Default`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CursorShape {
    #[default]
    Default,
    Pointer,
    Text,
    Grab,
    Grabbing,
    Crosshair,
    ResizeEw,
    ResizeNs,
    ResizeNesw,
    ResizeNwse,
    NotAllowed,
    Alias,
    Copy,
    ContextMenu,
}

/// One cursor observation. `t` is seconds since the capture epoch (same clock
/// as video frames/audio); `x`/`y` are normalized 0..=1 inside the capture
/// rect (out-of-bounds positions clamp deterministically).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorSample {
    pub t: f64,
    pub x: f64,
    pub y: f64,
    pub kind: CursorKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<CursorShape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<CursorButton>,
}

/// Rebase sample times onto the video-start timeline: subtract the first
/// frame's epoch offset and drop pre-first-frame samples — the same
/// "video_start" semantics audio lanes get via `fit_pcm_to` (F-8: on Linux
/// the portal picker can wait arbitrarily long, so epoch-relative cursor
/// times would otherwise shift the whole track).
pub fn rebase_to_video_start(track: &mut CursorTrack, first_frame_ts: Duration) {
    let off = first_frame_ts.as_secs_f64();
    track.samples.retain_mut(|s| {
        s.t -= off;
        // 1 ms tolerance for float/clock jitter at the boundary.
        if s.t < 0.0 && s.t > -0.001 {
            s.t = 0.0;
        }
        s.t >= 0.0
    });
}

/// The finished artifact written as `cursor.json`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorTrack {
    pub version: u32,
    /// Global rect the recording covers, in physical screen pixels.
    pub capture_rect: Rect,
    /// DPI scale of the captured display (1.0 for windows/unknown).
    pub scale_factor: f64,
    pub samples: Vec<CursorSample>,
}

/// One platform cursor read: global position (physical px) + shape.
pub type CursorReading = (f64, f64, CursorShape);

/// Live cursor sampler. Spawn via [`CursorTracker::start`]; [`CursorTracker::stop`]
/// (or `Drop`) halts the thread and returns the collected [`CursorTrack`].
pub struct CursorTracker {
    stop: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<CursorSample>>>,
    thread: Option<std::thread::JoinHandle<()>>,
    click_hook: Option<ClickHook>,
    capture_rect: Rect,
    scale_factor: f64,
}

/// Platform click-event hook guard (R3.1). Real impl on Windows+`wgc-capture`;
/// a never-constructed stub elsewhere so the field type-checks on all targets.
#[cfg(all(windows, feature = "wgc-capture"))]
use crate::backend::windows::cursor::ClickHook as ClickHookInner;
#[cfg(all(windows, feature = "wgc-capture"))]
type ClickHook = ClickHookInner;
#[cfg(not(all(windows, feature = "wgc-capture")))]
struct ClickHook;

impl CursorTracker {
    /// Start sampling at 60 Hz against `epoch`. `capture_rect` is the GLOBAL
    /// rect (physical px, same space as `GetCursorPos`) of the recorded area —
    /// crop-aware: the caller passes the output region, not the full source.
    pub fn start(epoch: Instant, capture_rect: Rect, scale_factor: f64) -> Self {
        let tracker = Self::start_with(epoch, capture_rect, scale_factor, platform_sample);
        // R3.1: attach OS click events (Windows WH_MOUSE_LL) into the same
        // sample stream. Failure to install is non-fatal — moves still track.
        #[cfg(all(windows, feature = "wgc-capture"))]
        let tracker = {
            let mut t = tracker;
            t.click_hook = crate::backend::windows::cursor::ClickHook::start(
                epoch,
                capture_rect,
                t.samples.clone(),
            );
            t
        };
        tracker
    }

    /// Test hook: current sample count (tests poll instead of sleeping a
    /// fixed interval — thread spawn can lag under parallel test load).
    #[cfg(test)]
    pub fn sample_count(&self) -> usize {
        self.samples.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Testable core: the sampler function is injected so unit tests don't
    /// need a real cursor.
    pub fn start_with(
        epoch: Instant,
        capture_rect: Rect,
        scale_factor: f64,
        sampler: fn() -> Option<CursorReading>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let samples = Arc::new(Mutex::new(Vec::new()));
        let (s2, m2) = (stop.clone(), samples.clone());
        let rect = capture_rect;
        let thread = std::thread::Builder::new()
            .name("cursor-track".into())
            .spawn(move || {
                let period = Duration::from_secs_f64(1.0 / SAMPLE_HZ);
                let mut last = Instant::now();
                while !s2.load(Ordering::Relaxed) {
                    if let Some((x, y, shape)) = sampler() {
                        if rect.w > 0.0 && rect.h > 0.0 {
                            let nx = ((x - rect.x) / rect.w).clamp(0.0, 1.0);
                            let ny = ((y - rect.y) / rect.h).clamp(0.0, 1.0);
                            m2.lock().unwrap_or_else(|e| e.into_inner()).push(CursorSample {
                                t: epoch.elapsed().as_secs_f64(),
                                x: nx,
                                y: ny,
                                kind: CursorKind::Move,
                                shape: Some(shape),
                                button: None,
                            });
                        }
                    }
                    // Fixed cadence: sleep the remainder of the 16.6 ms slot.
                    let elapsed = last.elapsed();
                    if elapsed < period {
                        std::thread::sleep(period - elapsed);
                    }
                    last = Instant::now();
                }
            })
            .ok();
        CursorTracker { stop, samples, thread, click_hook: None, capture_rect, scale_factor }
    }

    /// Halt the sampler and build the track. Safe to call once; `Drop` also
    /// halts (track is then discarded).
    pub fn stop(mut self) -> CursorTrack {
        self.halt();
        let samples = std::mem::take(&mut *self.samples.lock().unwrap_or_else(|e| e.into_inner()));
        CursorTrack {
            version: CURSOR_TRACK_VERSION,
            capture_rect: self.capture_rect,
            scale_factor: self.scale_factor,
            samples,
        }
    }

    fn halt(&mut self) {
        // Stop click pushes first so no sample lands after the track is taken.
        self.click_hook = None;
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for CursorTracker {
    fn drop(&mut self) {
        self.halt();
    }
}

/// Platform cursor read. Windows: `GetCursorPos` + `GetCursorInfo` (shape via
/// stock-cursor handle comparison). Everywhere else: `None` → empty track.
#[cfg(all(windows, feature = "wgc-capture"))]
fn platform_sample() -> Option<CursorReading> {
    crate::backend::windows::cursor::sample()
}

#[cfg(not(all(windows, feature = "wgc-capture")))]
fn platform_sample() -> Option<CursorReading> {
    None
}

/// Write `track` as `cursor.json` atomically — tmp + fsync + rename + dir
/// fsync (best effort), same durability contract as `project.rs` JSON writes
/// (CODEX R4 MED-6). A crash mid-write never leaves a truncated artifact.
pub fn write_track(path: &std::path::Path, track: &CursorTrack) -> std::io::Result<()> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "cursor.json".into());
    let tmp = path.with_file_name(format!(".{name}.tmp.{}", std::process::id()));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(track).map_err(std::io::Error::other)?)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    if let Some(dir) = path.parent() {
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_POS: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));

    fn scripted_sampler() -> Option<CursorReading> {
        let mut p = TEST_POS.lock().unwrap();
        p.0 += 10.0;
        p.1 += 5.0;
        Some((p.0, p.1, CursorShape::Pointer))
    }

    #[test]
    fn tracker_normalizes_to_capture_rect() {
        // Start inside the rect so the first reading isn't clamped.
        *TEST_POS.lock().unwrap() = (100.0, 50.0);
        let epoch = Instant::now();
        // Rect 100,50 400x300 in global px; sampler emits global px positions.
        let rect = Rect { x: 100.0, y: 50.0, w: 400.0, h: 300.0 };
        let tracker = CursorTracker::start_with(epoch, rect, 1.0, scripted_sampler);
        std::thread::sleep(Duration::from_millis(80)); // ~5 samples at 60Hz
        let track = tracker.stop();
        assert!(!track.samples.is_empty(), "samples collected");
        assert_eq!(track.version, CURSOR_TRACK_VERSION);
        assert_eq!(track.capture_rect, rect);
        // First sample at (110,55) → normalized ((110-100)/400, (55-50)/300).
        let s = &track.samples[0];
        assert!((s.x - 0.025).abs() < 0.01, "x={} expected ~0.025", s.x);
        assert!((s.y - 0.0167).abs() < 0.01, "y={}", s.y);
        assert_eq!(s.kind, CursorKind::Move);
        assert_eq!(s.shape, Some(CursorShape::Pointer));
        // t is seconds since epoch — small positive.
        assert!(s.t >= 0.0 && s.t < 1.0);
    }

    #[test]
    fn tracker_clamps_out_of_bounds() {
        fn far_sampler() -> Option<CursorReading> {
            Some((-5000.0, 99999.0, CursorShape::Default))
        }
        let rect = Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0 };
        let tracker = CursorTracker::start_with(Instant::now(), rect, 1.0, far_sampler);
        // Poll instead of a fixed sleep: under parallel test load the
        // sampler thread may not be scheduled within a few ms.
        let deadline = Instant::now() + Duration::from_secs(5);
        while tracker.sample_count() == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let track = tracker.stop();
        assert!(!track.samples.is_empty());
        for s in &track.samples {
            assert_eq!((s.x, s.y), (0.0, 1.0));
        }
    }

    #[test]
    fn write_track_is_atomic_and_serializes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cursor.json");
        let track = CursorTrack {
            version: 1,
            capture_rect: Rect { x: 0.0, y: 0.0, w: 100.0, h: 50.0 },
            scale_factor: 1.5,
            samples: vec![CursorSample { t: 0.016, x: 0.5, y: 0.25, kind: CursorKind::Move, shape: Some(CursorShape::Text), button: None }],
        };
        write_track(&path, &track).unwrap();
        assert!(path.is_file());
        assert!(!dir.path().join("cursor.json.tmp").exists(), "tmp renamed away");
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["version"], 1);
        assert_eq!(v["scaleFactor"], 1.5);
        assert_eq!(v["samples"][0]["kind"], "move");
        assert_eq!(v["samples"][0]["shape"], "text");
    }

    /// F-8: epoch-relative samples rebase onto first_frame_ts — the Linux
    /// portal picker can delay the first frame arbitrarily.
    #[test]
    fn rebase_drops_pre_first_frame_and_shifts() {
        let mut track = CursorTrack {
            version: 1,
            capture_rect: Rect { x: 0.0, y: 0.0, w: 100.0, h: 50.0 },
            scale_factor: 1.0,
            samples: vec![
                CursorSample { t: 10.0, x: 0.0, y: 0.0, kind: CursorKind::Move, shape: None, button: None },
                CursorSample { t: 12.0, x: 0.0, y: 0.0, kind: CursorKind::Move, shape: None, button: None },
                CursorSample { t: 12.5, x: 0.0, y: 0.0, kind: CursorKind::Move, shape: None, button: None },
            ],
        };
        rebase_to_video_start(&mut track, Duration::from_secs_f64(12.0));
        assert_eq!(track.samples.len(), 2);
        assert_eq!(track.samples[0].t, 0.0);
        assert!((track.samples[1].t - 0.5).abs() < 1e-9);
    }
}
