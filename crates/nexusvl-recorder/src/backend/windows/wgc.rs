// Portions derived from Capptivo v1.0.4 (MIT), Copyright its authors.
// https://github.com/SECHAK-AG/capptivo — see THIRD_PARTY_NOTICES.md.
// backend/windows/wgc.rs in NexusVL (AGPL-3.0-or-later).

//! WGC (Windows.Graphics.Capture) video backend — windows-capture 2.x.
//!
//! Ported from the proven CODEX PoC (`rec-sync-reference/main.rs`):
//! `GraphicsCaptureApiHandler` on a `Monitor`/`Window`, `Frame::buffer()` →
//! `as_nopadding_buffer()` (unpadded BGRA) → bounded channel as `RawFrame`
//! timestamped against the capture epoch.
//!
//! Uses `start_free_threaded` (the capture thread runs its own message loop —
//! `start()` would block the caller). The returned `CaptureControl` is owned by
//! the handle's stop closure; `stop()` posts WM_QUIT and joins the thread.
//!
//! Source ids: `"display:<index>"` (Monitor::enumerate order) and
//! `"window:<index>"` (Window::enumerate order). Indices are session-stable
//! enough for R1; a persistent HWND-based id is a later refinement.

use super::cursor;
use crate::backend::{CaptureBackend, CaptureHandle, RawFrame};
use crate::model::{CaptureConfig, CaptureDevice, CaptureSource, CaptureSourceKind, MicrophoneDevice, Rect};
use anyhow::{anyhow, bail, Result};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::mpsc;
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    GraphicsCaptureItemType, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};
use windows_capture::window::Window;

/// Frame channel bound: ~8 frames ≈ 260 ms at 30 fps (ARCH §3.2).
const FRAME_CHANNEL_CAP: usize = 8;

/// WGC capture backend. Stateless — safe to share; each `start` spawns its
/// own capture session.
#[derive(Debug, Default)]
pub struct WgcBackend;

impl WgcBackend {
    pub fn new() -> Self {
        WgcBackend
    }
}

impl CaptureBackend for WgcBackend {
    fn name(&self) -> &'static str {
        "windows-wgc"
    }

    fn is_supported(&self) -> bool {
        true // compiled only on Windows with the feature
    }

    fn has_permission(&self) -> bool {
        true // Windows has no screen-recording permission gate
    }

    fn request_permission(&self) -> Result<()> {
        Ok(())
    }

    fn list_sources(&self, _include_thumbnails: bool) -> Result<Vec<CaptureSource>> {
        let mut out = Vec::new();
        for (i, m) in Monitor::enumerate()
            .map_err(|e| anyhow!("monitor enumerate: {e}"))?
            .into_iter()
            .enumerate()
        {
            out.push(CaptureSource {
                id: format!("display:{i}"),
                kind: CaptureSourceKind::Display,
                title: m.name().unwrap_or_else(|_| format!("Display {i}")),
                width: m.width().unwrap_or(0),
                height: m.height().unwrap_or(0),
                is_primary: i == 0,
                thumbnail: None, // thumbnails are expensive; R1 leaves them empty
                available: true,
                availability: crate::permissions::SourceAvailability::Available,
                reason: None,
            });
        }
        for (i, w) in Window::enumerate()
            .map_err(|e| anyhow!("window enumerate: {e}"))?
            .into_iter()
            .enumerate()
        {
            let title = w.title().unwrap_or_else(|_| format!("Window {i}"));
            if title.trim().is_empty() {
                continue; // untitled shell windows make useless sources
            }
            // Report PHYSICAL frame pixels (what WGC delivers), not the
            // possibly-virtualized `rect()` — UI math keys off these dims.
            let (pw, ph) = window_rect_physical(&w)
                .map(|(l, t, r, b)| ((r - l).max(0) as u32, (b - t).max(0) as u32))
                .unwrap_or_else(|_| (w.width().unwrap_or(0).max(0) as u32, w.height().unwrap_or(0).max(0) as u32));
            out.push(CaptureSource {
                id: format!("window:{i}"),
                kind: CaptureSourceKind::Window,
                title,
                width: pw,
                height: ph,
                is_primary: false,
                thumbnail: None,
                available: true,
                availability: crate::permissions::SourceAvailability::Available,
                reason: None,
            });
        }
        Ok(out)
    }

    fn list_devices(&self) -> Result<Vec<CaptureDevice>> {
        Ok(Vec::new()) // camera PiP is R3+
    }

    fn list_microphones(&self) -> Result<Vec<MicrophoneDevice>> {
        crate::backend::windows::audio::list_microphones()
    }

    fn start(&self, config: &CaptureConfig) -> Result<CaptureHandle> {
        let epoch = Instant::now();
        let (tx, rx) = mpsc::channel::<RawFrame>(FRAME_CHANNEL_CAP);
        let dropped = Arc::new(AtomicU64::new(0));

        let item = resolve_source(&config.source_id)?;
        let (width, height) = item_size(&item)?;

        // R2 region crop (ARCH-wrecr2design §1): WGC has no native sub-rect,
        // so frames are sliced on the capture thread. Crop space:
        //  - display sources: display-local LOGICAL (DIP) points × monitor DPI
        //    scale → frame pixels;
        //  - window sources: window-local LOGICAL (DIP) points × the window's
        //    own DPI (`GetDpiForWindow`/96) → frame pixels. DIP everywhere —
        //    the UI never has to know physical px (CODEX R4 HIGH-1).
        // The result is clamped to the source; a full-frame crop passes frames
        // through unsliced.
        let crop = match config.crop {
            Some(c) => {
                let scale = match &item {
                    CaptureItem::Monitor(m) => monitor_scale(m),
                    CaptureItem::Window(w) => window_scale(w),
                };
                crop_to_pixels(&c, width, height, scale)?
            }
            None => None,
        };
        let (out_w, out_h) = crop.map(|(_, _, w, h)| (w, h)).unwrap_or((width, height));

        // R3 cursor track (ARCH-wrecr3design §2.2): global rect of the
        // recorded OUTPUT region in physical px + DPI scale — the space
        // `GetCursorPos` reports in. Crop-aware: the crop offset shifts the
        // origin so normalized samples land on the visible area.
        let (capture_rect, capture_scale) = output_geometry(&item, crop);

        // cpal audio: loopback (system) + mic, timestamped vs the same epoch.
        let mut audio = None;
        let mut mic = None;
        let mut audio_guards = Vec::new();
        if config.system_audio {
            let (arx, guard) = crate::backend::windows::audio::start_loopback(epoch)?;
            audio = Some(arx);
            audio_guards.push(guard);
        }
        if config.microphone {
            let (mrx, guard) = crate::backend::windows::audio::start_mic(epoch)?;
            mic = Some(mrx);
            audio_guards.push(guard);
        }

        let flags = CaptureFlags { tx, dropped: dropped.clone(), epoch, src_w: width, src_h: height, crop };
        let control = match item {
            CaptureItem::Monitor(m) => start_wgc(m, flags)?,
            CaptureItem::Window(w) => start_wgc(w, flags)?,
        };

        let mut handle = CaptureHandle::new(
            out_w,
            out_h,
            if config.fps > 0 { config.fps } else { 30 },
            rx,
            dropped,
            {
                Box::new(move || {
                    // cpal streams die with the closure; WGC thread is joined.
                    let _ = control.stop();
                    drop(audio_guards);
                }) as Box<dyn FnOnce() + Send>
            },
        );
        handle.audio = audio;
        handle.mic = mic;
        handle.epoch = epoch;
        handle.capture_rect = capture_rect;
        handle.capture_scale = capture_scale;
        Ok(handle)
    }
}

enum CaptureItem {
    Monitor(Monitor),
    Window(Window),
}

fn item_size(item: &CaptureItem) -> Result<(u32, u32)> {
    match item {
        CaptureItem::Monitor(m) => Ok((m.width()?, m.height()?)),
        CaptureItem::Window(w) => {
            // Frame pixels = physical window size. `w.rect()` is physical for
            // DPI-aware callers but virtualized for unaware ones — normalize.
            let (l, t, r, b) = window_rect_physical(w)?;
            Ok(((r - l).max(0) as u32, (b - t).max(0) as u32))
        }
    }
}

/// `GetWindowRect` corner tuple `(left, top, right, bottom)` in PHYSICAL
/// screen pixels, regardless of this process's DPI awareness. WGC window
/// frames, the cursor track (`GetCursorPos` = physical) and crop clamping
/// all live in physical px; an unaware caller would otherwise get
/// system-DPI-virtualized coordinates and every derived rect would be off
/// by the DPI factor on HiDPI (CODEX R4 HIGH-1).
fn window_rect_physical(w: &Window) -> Result<(i32, i32, i32, i32)> {
    use windows_sys::Win32::UI::HiDpi::{
        GetAwarenessFromDpiAwarenessContext, GetDpiForSystem, GetThreadDpiAwarenessContext,
        DPI_AWARENESS_UNAWARE,
    };
    let r = w.rect()?;
    let raw = (r.left, r.top, r.right, r.bottom);
    // UNAWARE (incl. GDI-scaled unaware) callers get virtualized coords in
    // system-DPI logical px → multiply by the system scale. Aware callers
    // (the desktop app runs PER_MONITOR_AWARE_V2 via tao) get physical px.
    let awareness = unsafe { GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()) };
    if awareness == DPI_AWARENESS_UNAWARE {
        let dpi = unsafe { GetDpiForSystem() };
        if dpi > 0 {
            let s = dpi as f64 / 96.0;
            return Ok((
                (raw.0 as f64 * s).round() as i32,
                (raw.1 as f64 * s).round() as i32,
                (raw.2 as f64 * s).round() as i32,
                (raw.3 as f64 * s).round() as i32,
            ));
        }
    }
    Ok(raw)
}

/// Window DPI scale (effective DPI of the monitor the window is on / 96) —
/// converts window-local DIP crop coords into frame pixels. Falls back to
/// 1.0 when the query fails or returns nonsense.
fn window_scale(w: &Window) -> f64 {
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    let dpi = unsafe { GetDpiForWindow(w.as_raw_hwnd() as windows_sys::Win32::Foundation::HWND) };
    if dpi > 0 { (dpi as f64 / 96.0).clamp(0.5, 4.0) } else { 1.0 }
}

/// Map `"display:<i>"` / `"window:<i>"` / `""` (primary display) to an item.
fn resolve_source(source_id: &str) -> Result<CaptureItem> {
    let id = source_id.trim();
    if id.is_empty() || id == "display:0" {
        return Ok(CaptureItem::Monitor(Monitor::primary().map_err(|e| anyhow!("primary monitor: {e}"))?));
    }
    if let Some(rest) = id.strip_prefix("display:") {
        let i: usize = rest.parse().map_err(|_| anyhow!("bad display id '{id}'"))?;
        return Ok(CaptureItem::Monitor(Monitor::from_index(i).map_err(|e| anyhow!("display {i}: {e}"))?));
    }
    if let Some(rest) = id.strip_prefix("window:") {
        let i: usize = rest.parse().map_err(|_| anyhow!("bad window id '{id}'"))?;
        let w = Window::enumerate()
            .map_err(|e| anyhow!("window enumerate: {e}"))?
            .into_iter()
            .nth(i)
            .ok_or_else(|| anyhow!("window index {i} out of range"))?;
        return Ok(CaptureItem::Window(w));
    }
    // Unknown scheme → try a window title match, then fail.
    if let Ok(w) = Window::from_name(id) {
        return Ok(CaptureItem::Window(w));
    }
    bail!("unsupported capture source '{id}'")
}

/// Flags shared with the WGC handler (runs on the capture thread).
struct CaptureFlags {
    tx: mpsc::Sender<RawFrame>,
    dropped: Arc<AtomicU64>,
    epoch: Instant,
    /// Full source size in frame pixels (pre-crop).
    src_w: u32,
    src_h: u32,
    /// Region crop in frame pixels `(x, y, w, h)`; `None` = full frame.
    crop: Option<(u32, u32, u32, u32)>,
}

/// Monitor DPI scale factor (effective DPI / 96). Falls back to 1.0 when the
/// query fails — worst case is a proportional crop, never a panic.
fn monitor_scale(m: &Monitor) -> f64 {
    use windows_sys::Win32::Graphics::Gdi::HMONITOR;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let hmon = m.as_raw_hmonitor() as HMONITOR;
    let (mut x, mut y) = (0u32, 0u32);
    // GetDpiForMonitor returns HRESULT (i32 in windows-sys); S_OK = 0.
    let hr = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    if hr >= 0 && x > 0 {
        (x as f64 / 96.0).clamp(0.5, 4.0)
    } else {
        1.0
    }
}

/// Global rect (physical screen px) of the recorded output region + its DPI
/// scale — the normalization space for the R3 cursor track. The crop offset
/// (frame px) is added to the source's global origin. `None` rect when the OS
/// can't report the monitor/window geometry; the cursor track then stays
/// empty rather than failing the recording.
fn output_geometry(
    item: &CaptureItem,
    crop: Option<(u32, u32, u32, u32)>,
) -> (Option<Rect>, f64) {
    let (base, scale) = match item {
        CaptureItem::Monitor(m) => (
            cursor::monitor_rect(m.as_raw_hmonitor() as windows_sys::Win32::Graphics::Gdi::HMONITOR),
            monitor_scale(m),
        ),
        CaptureItem::Window(w) => match window_rect_physical(w) {
            Ok((l, t, r, b)) => (
                Some(Rect {
                    x: l as f64,
                    y: t as f64,
                    w: (r - l).max(0) as f64,
                    h: (b - t).max(0) as f64,
                }),
                window_scale(w),
            ),
            Err(_) => (None, 1.0),
        },
    };
    let Some(mut r) = base else { return (None, scale) };
    if let Some((cx, cy, cw, ch)) = crop {
        r.x += cx as f64;
        r.y += cy as f64;
        r.w = cw as f64;
        r.h = ch as f64;
    }
    (Some(r), scale)
}

/// Convert a logical/pixel crop rect into an integer pixel rect inside the
/// `src_w × src_h` frame, clamped to the source bounds. Returns `None` when
/// the crop covers the whole frame (no slicing needed). Errors on degenerate
/// or fully-outside rects.
fn crop_to_pixels(crop: &Rect, src_w: u32, src_h: u32, scale: f64) -> Result<Option<(u32, u32, u32, u32)>> {
    if !(crop.w.is_finite() && crop.h.is_finite() && crop.w > 0.0 && crop.h > 0.0) {
        bail!("invalid capture crop");
    }
    let x = (crop.x * scale).round();
    let y = (crop.y * scale).round();
    let w = (crop.w * scale).round().max(1.0);
    let h = (crop.h * scale).round().max(1.0);
    // Fully outside the source → error, not a clamped 1px black stub (L-3).
    if x + w <= 0.0 || x >= src_w as f64 || y + h <= 0.0 || y >= src_h as f64 {
        bail!("capture crop is fully outside the source");
    }
    // Keep the rect inside the frame: floor/ceil the intersection with the
    // source bounds — a partially-outside crop keeps its true visible part
    // and the result is always integer pixels inside the frame.
    let x0 = x.floor().max(0.0);
    let y0 = y.floor().max(0.0);
    let x1 = (x + w).ceil().min(src_w as f64);
    let y1 = (y + h).ceil().min(src_h as f64);
    if x1 <= x0 || y1 <= y0 {
        bail!("capture crop is empty after clamping");
    }
    let r = (x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32);
    if r == (0, 0, src_w, src_h) {
        return Ok(None);
    }
    Ok(Some(r))
}

struct WgcHandler {
    flags: CaptureFlags,
}

impl GraphicsCaptureApiHandler for WgcHandler {
    type Flags = CaptureFlags;
    type Error = anyhow::Error;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(WgcHandler { flags: ctx.flags })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, _control: InternalCaptureControl) -> Result<(), Self::Error> {
        let mut buf = Vec::new();
        let fb = frame.buffer()?;
        let raw = fb.as_nopadding_buffer(&mut buf);
        // `as_nopadding_buffer` → tightly packed rows, stride = src_w * 4.
        let (w, h, data) = match self.flags.crop {
            Some((cx, cy, cw, ch)) => {
                let src_stride = self.flags.src_w as usize * 4;
                let row = cw as usize * 4;
                let mut out = Vec::with_capacity(row * ch as usize);
                for y in 0..ch as usize {
                    let off = (cy as usize + y) * src_stride + cx as usize * 4;
                    if let Some(slice) = raw.get(off..off + row) {
                        out.extend_from_slice(slice);
                    }
                }
                out.resize(row * ch as usize, 0);
                (cw, ch, out)
            }
            None => (self.flags.src_w, self.flags.src_h, raw.to_vec()),
        };
        let f = RawFrame {
            width: w,
            height: h,
            bytes_per_row: w * 4,
            data,
            timestamp: self.flags.epoch.elapsed(),
        };
        // Bounded channel: drop newest on overflow, count it — never block
        // the capture thread (ARCH §3.2).
        match self.flags.tx.try_send(f) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) | Err(mpsc::error::TrySendError::Closed(_)) => {
                self.flags.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// Start WGC on its own thread; returns the control handle for teardown.
/// `CaptureControl` is `Send` (owns a JoinHandle + Arc state).
fn start_wgc<T>(item: T, flags: CaptureFlags) -> Result<windows_capture::capture::CaptureControl<WgcHandler, anyhow::Error>>
where
    T: TryInto<GraphicsCaptureItemType> + Send + 'static,
    T::Error: std::fmt::Display,
{
    let settings = Settings::new(
        item,
        CursorCaptureSettings::WithoutCursor, // cursor compositing is R3
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        flags,
    );
    WgcHandler::start_free_threaded(settings).map_err(|e| anyhow!("wgc start: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoder::find_ffmpeg;
    use crate::model::{RecordingSpec, Rect};
    use crate::pipeline::NativePipeline;
    use std::sync::Arc;
    use std::time::Duration;

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    /// Crop → pixel mapping: scale, clamp, full-frame passthrough, errors.
    #[test]
    fn crop_to_pixels_scales_clamps_and_rejects() {
        // Logical→physical at 150% DPI (scale 1.5).
        assert_eq!(crop_to_pixels(&r(100.0, 50.0, 200.0, 100.0), 1920, 1080, 1.5).unwrap(),
                   Some((150, 75, 300, 150)));
        // Clamped to the right/bottom edge.
        assert_eq!(crop_to_pixels(&r(1800.0, 1000.0, 500.0, 500.0), 1920, 1080, 1.0).unwrap(),
                   Some((1800, 1000, 120, 80)));
        // Fully covering the frame → None (unsliced passthrough).
        assert_eq!(crop_to_pixels(&r(0.0, 0.0, 1920.0, 1080.0), 1920, 1080, 1.0).unwrap(), None);
        // Oversized crop clamps to full frame → also None.
        assert_eq!(crop_to_pixels(&r(-50.0, -50.0, 4000.0, 3000.0), 1920, 1080, 1.0).unwrap(), None);
        // Degenerate inputs are errors, not panics.
        assert!(crop_to_pixels(&r(0.0, 0.0, 0.0, 100.0), 1920, 1080, 1.0).is_err());
        assert!(crop_to_pixels(&r(0.0, 0.0, f64::NAN, 100.0), 1920, 1080, 1.0).is_err());
        assert!(crop_to_pixels(&r(5000.0, 5000.0, 100.0, 100.0), 1920, 1080, 1.0).is_err(),
                "fully-outside crop must error, not emit a 1px stub");
        // Partially outside keeps only its visible part.
        assert_eq!(crop_to_pixels(&r(-50.0, -50.0, 100.0, 100.0), 1920, 1080, 1.0).unwrap(),
                   Some((0, 0, 50, 50)));
    }

    /// Real monitor DPI query — just verifies it returns a sane scale.
    #[test]
    fn monitor_scale_returns_sane_value() {
        if let Ok(m) = Monitor::primary() {
            let s = monitor_scale(&m);
            assert!((0.5..=4.0).contains(&s), "dpi scale {s}");
        }
    }

    /// Real WGC smoke: 800 ms of the primary display through the full
    /// pipeline → MP4. Ignored by default (needs a display + session 1);
    /// run with `cargo test -p nexusvl-recorder --features wgc-capture
    /// -- --ignored wgc_smoke`.
    #[tokio::test]
    #[ignore]
    async fn wgc_smoke_records_mp4() {
        let ffmpeg = find_ffmpeg().expect("ffmpeg required for smoke test");
        let dir = tempfile::tempdir().unwrap();
        let backend = Arc::new(WgcBackend::new());
        let sources = backend.list_sources(false).unwrap();
        assert!(!sources.is_empty(), "at least one display");
        let pipeline = NativePipeline::new(backend, ffmpeg);
        let session = pipeline
            .start(&RecordingSpec { fps: 30, ..Default::default() }, dir.path())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;
        let rec = session.stop().await.unwrap();
        assert!(rec.path.is_file() && rec.bytes > 1_000);
        eprintln!("wgc smoke: {} bytes → {}", rec.bytes, rec.path.display());
    }

    /// Real WGC region-crop smoke: center 25% of the primary display in
    /// logical (DIP) coords → MP4 whose video stream is ~¼ of the monitor.
    /// Ignored like the full-frame smoke; run with
    /// `cargo test -p nexusvl-recorder --features wgc-capture -- --ignored wgc_smoke_crop`.
    #[tokio::test]
    #[ignore]
    async fn wgc_smoke_crop_records_region() {
        let ffmpeg = find_ffmpeg().expect("ffmpeg required for smoke test");
        let dir = tempfile::tempdir().unwrap();
        let m = Monitor::primary().expect("primary monitor");
        let scale = monitor_scale(&m);
        let pw = m.width().unwrap() as f64 / scale; // logical size
        let ph = m.height().unwrap() as f64 / scale;
        let crop = Rect {
            x: pw * 0.375, y: ph * 0.375,
            w: pw * 0.25, h: ph * 0.25,
        };
        let backend = Arc::new(WgcBackend::new());
        let pipeline = NativePipeline::new(backend, ffmpeg);
        let session = pipeline
            .start(&RecordingSpec { fps: 30, area: Some(crop), ..Default::default() }, dir.path())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        let rec = session.stop().await.unwrap();
        assert!(rec.path.is_file() && rec.bytes > 500);
        if let Some(probe) = crate::encoder::find_ffprobe() {
            let out = std::process::Command::new(probe)
                .args(["-hide_banner", "-v", "error", "-select_streams", "v:0",
                       "-show_entries", "stream=width,height", "-of", "csv=p=0"])
                .arg(&rec.path).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            let nums: Vec<u32> = text.split(',').filter_map(|s| s.trim().parse().ok()).collect();
            assert_eq!(nums.len(), 2, "probe output: {text}");
            let (ew, eh) = (nums[0], nums[1]);
            let (mw, mh) = (m.width().unwrap(), m.height().unwrap());
            // ±4 px tolerance for DPI rounding.
            assert!((ew as i64 - mw as i64 / 4).abs() <= 8, "width {ew} vs ~{}", mw / 4);
            assert!((eh as i64 - mh as i64 / 4).abs() <= 8, "height {eh} vs ~{}", mh / 4);
            eprintln!("crop smoke: {}x{} → {}x{}", mw, mh, ew, eh);
        }
    }

    /// Real WGC + cursor-track smoke: `cursor_fx` → cursor.json next to
    /// final.mp4 with real 60 Hz samples normalized to the capture rect.
    /// Ignored like the other smokes; run with
    /// `cargo test -p nexusvl-recorder --features wgc-capture -- --ignored wgc_smoke_cursor`.
    #[tokio::test]
    #[ignore]
    async fn wgc_smoke_cursor_records_track() {
        let ffmpeg = find_ffmpeg().expect("ffmpeg required for smoke test");
        let dir = tempfile::tempdir().unwrap();
        let backend = Arc::new(WgcBackend::new());
        let pipeline = NativePipeline::new(backend, ffmpeg);
        let session = pipeline
            .start(&RecordingSpec { fps: 30, cursor_fx: true, ..Default::default() }, dir.path())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        let rec = session.stop().await.unwrap();
        let cursor_path = rec.path.with_file_name("cursor.json");
        assert!(cursor_path.is_file(), "cursor.json written");
        let v: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&cursor_path).unwrap()).unwrap();
        assert_eq!(v["version"], crate::cursor::CURSOR_TRACK_VERSION);
        let samples = v["samples"].as_array().unwrap();
        // ~700 ms at 60 Hz → dozens of real samples on a live desktop.
        assert!(samples.len() > 20, "expected real cursor samples, got {}", samples.len());
        let s = &samples[0];
        for k in ["t", "x", "y", "kind"] {
            assert!(s.get(k).is_some(), "sample field {k}");
        }
        eprintln!("cursor smoke: {} samples → {}", samples.len(), cursor_path.display());
    }
}
