//! E4 preview session tests — W-NITS-BACKLOG-2 (CODEX-we4review nits 2+3).
//!
//! Part 1: `PreviewSession` lifecycle over `open_with_decoders` + mock
//! decoders — no ffmpeg needed, runs in the default `cargo test`.
//! Part 2: ffmpeg-gated smoke — preview-vs-export pixel parity under
//! letterbox (`screen-center` + aspect mismatch) and cover-crop
//! (`screen-fill-crop`) layouts. Ignored by default; run with
//! `cargo test -p nexusvl-editor-engine -- --ignored`.
//!
//! Parity note: the preview compositor blits with nearest-neighbor while
//! export scales inside ffmpeg — exact per-pixel equality is NOT expected
//! (and not claimed). The smoke compares canvas dims, layout structure
//! (background bars vs filled crop) and per-cell mean colors, which is
//! the honest parity signal for this path pair (§13: GPU overlay parity
//! itself is proven pixel-exact by the engine unit test).

use nexusvl_editor_engine::document::{
    Canvas, ExportSettings, RenderDocument, RenderSource, RenderTimeline, Segment, TrackSet,
};
use nexusvl_editor_engine::error::Result as EngineResult;
use nexusvl_editor_engine::preview::session::PreviewOpenRequest;
use nexusvl_editor_engine::preview::{
    BitmapSurface, ClockState, DecodedRaw, FrameDecoder, PreviewSession, SurfaceKind,
};
use nexusvl_editor_engine::{load_project, ExportRequest};
use std::path::{Path, PathBuf};

// ------------------------------------------------------------ fixtures

struct MockDecoder {
    w: u32,
    h: u32,
    shade: u8,
}

impl FrameDecoder for MockDecoder {
    fn decode(&mut self, src_ms: i64) -> EngineResult<DecodedRaw> {
        Ok(DecodedRaw {
            rgba: vec![self.shade; (self.w * self.h * 4) as usize],
            width: self.w,
            height: self.h,
            pts_ms: src_ms,
        })
    }
}

fn doc() -> RenderDocument {
    RenderDocument {
        schema_version: 1,
        project_id: None,
        source: RenderSource {
            screen: "screen.mp4".into(),
            ..Default::default()
        },
        canvas: Canvas {
            width: 64,
            height: 48,
            fps: 10,
            background: "#102030".into(),
        },
        timeline: RenderTimeline {
            duration_ms: 1000,
            segments: vec![Segment {
                id: "s1".into(),
                start_ms: 0,
                end_ms: 1000,
                enabled: true,
            }],
        },
        tracks: TrackSet::default(),
        export: ExportSettings::default(),
        preview: Default::default(),
    }
}

fn session() -> PreviewSession {
    PreviewSession::open_with_decoders(
        doc(),
        PathBuf::from("."),
        Box::new(MockDecoder { w: 16, h: 16, shade: 200 }),
        None,
        (16, 16),
        None,
        1000,
        None,
        None,
        Vec::new(),
        Some(Box::new(BitmapSurface::new(64, 48))),
    )
    .unwrap()
}

// ------------------------------------------------- lifecycle (always run)

#[test]
fn open_play_pause_tick_close_lifecycle() {
    let mut s = session();
    let st = s.state();
    assert_eq!(st.state, ClockState::Ready);
    assert_eq!(st.duration_ms, 1000);
    assert_eq!(st.canvas, (64, 48, 10));
    assert_eq!(st.surface_kind, Some(SurfaceKind::BitmapFallback));
    assert!(!s.document_rev().is_empty());

    s.play(1.0).unwrap();
    assert_eq!(s.state().state, ClockState::Playing);
    s.tick(100).unwrap();
    assert!(s.state().position_ms > 0);
    assert!(s.stats().frames_presented >= 1);

    s.pause();
    assert_eq!(s.state().state, ClockState::Paused);
    let pos = s.state().position_ms;
    s.tick(500).unwrap();
    assert_eq!(s.state().position_ms, pos, "paused clock must not advance");

    s.close();
    assert_eq!(s.state().state, ClockState::Idle);
    assert_eq!(s.state().position_ms, 0);
}

/// CODEX-we4review nit 1 regression: `step`/`seek`/`scrub` must not leave
/// the clock parked in `Seeking`/`Scrubbing` — `present_current` finishes
/// the jump and restores the resume intent.
#[test]
fn step_seek_scrub_auto_finish_transient_state() {
    let mut s = session();

    // From Ready: step → Seeking → present → back to Ready.
    s.step(1).unwrap();
    assert_eq!(s.state().position_ms, 100, "+1 frame @10fps = 100ms");
    s.present_current().unwrap();
    assert_eq!(s.state().state, ClockState::Ready, "step must auto-finish");

    // From Paused: seek → Seeking → present → Paused. (pause() only
    // transitions Playing→Paused, so play first.)
    s.play(1.0).unwrap();
    s.pause();
    assert_eq!(s.state().state, ClockState::Paused);
    s.seek(500);
    assert_eq!(s.state().state, ClockState::Seeking);
    s.present_current().unwrap();
    assert_eq!(s.state().state, ClockState::Paused, "seek must restore pause");

    // From Playing: scrub → Scrubbing → present → Playing (resume intent).
    s.play(1.0).unwrap();
    s.scrub(250);
    assert_eq!(s.state().state, ClockState::Scrubbing);
    s.present_current().unwrap();
    assert_eq!(s.state().state, ClockState::Playing, "scrub must resume play");
}

/// Generation tokens: every target change bumps the generation that
/// stale scheduler/cache work is keyed to (accept §4/§5).
#[test]
fn target_changes_bump_generation() {
    let mut s = session();
    let g0 = s.state().generation;
    s.seek(100);
    let g1 = s.state().generation;
    assert!(g1 > g0);
    s.step(2).unwrap();
    let g2 = s.state().generation;
    assert!(g2 > g1);
    s.scrub(800);
    assert!(s.state().generation > g2);
    // Events expose the token advance to hosts.
    let events = s.drain_events();
    assert!(
        events.iter().any(|e| matches!(
            e,
            nexusvl_editor_engine::preview::PreviewEvent::Clock(
                nexusvl_editor_engine::preview::PlaybackEvent::GenerationAdvanced { .. }
            )
        )),
        "generation events must be observable"
    );
}

/// Cache caps: `preview.max_cached_frames` is a hard cap — rendering more
/// distinct output frames evicts (LRU), stats stay honest.
#[test]
fn cache_respects_frame_cap() {
    let mut d = doc();
    d.preview.max_cached_frames = 4;
    d.preview.max_cache_mb = 64;
    let mut s = PreviewSession::open_with_decoders(
        d,
        PathBuf::from("."),
        Box::new(MockDecoder { w: 16, h: 16, shade: 90 }),
        None,
        (16, 16),
        None,
        1000,
        None,
        None,
        Vec::new(),
        None,
    )
    .unwrap();
    // 10 distinct output frames @10fps over the 1s timeline.
    for ms in (0..=900).step_by(100) {
        s.render_at(ms).unwrap();
    }
    let cs = s.cache_stats();
    assert!(cs.entries <= 4, "entries {} must respect cap 4", cs.entries);
    assert!(cs.evictions > 0, "distinct frames beyond cap must evict");
    // Re-render the oldest position → miss again (evicted), recent → hit.
    s.render_at(0).unwrap();
    s.render_at(900).unwrap();
    let after = s.cache_stats();
    assert!(after.hits >= 1, "recent frame should hit cache");
}

#[test]
fn close_clears_cache_and_events_drain() {
    let mut s = session();
    s.render_at(100).unwrap();
    s.render_at(200).unwrap();
    assert!(s.cache_stats().entries > 0);
    s.play(1.0).unwrap();
    let _ = s.drain_events();
    s.close();
    assert_eq!(s.cache_stats().entries, 0, "close must clear the cache");
    assert_eq!(s.state().state, ClockState::Idle);
}

#[test]
fn present_without_surface_still_composes() {
    // Surface is optional — render path must work headless (parity tests).
    let mut d = doc();
    d.preview.enabled = true;
    let mut s = PreviewSession::open_with_decoders(
        d,
        PathBuf::from("."),
        Box::new(MockDecoder { w: 8, h: 8, shade: 77 }),
        None,
        (8, 8),
        None,
        1000,
        None,
        None,
        Vec::new(),
        None,
    )
    .unwrap();
    assert_eq!(s.surface_kind(), None);
    let f = s.render_at(0).unwrap();
    assert_eq!((f.width, f.height), (64, 48));
}

// --------------------------------------- ffmpeg e2e (ignored by default)

fn ffmpeg() -> Option<PathBuf> {
    nexusvl_recorder::find_ffmpeg()
}

fn ffprobe() -> Option<PathBuf> {
    nexusvl_recorder::encoder::find_ffprobe()
}

/// Minimal R4 project: 2s 64x48 testsrc screen.mp4 + manifest (same
/// fixture shape as tests/export_e2e.rs).
fn make_project(dir: &Path) {
    let ff = ffmpeg().expect("ffmpeg required for e2e");
    let out = dir.join("screen.mp4");
    let st = std::process::Command::new(&ff)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "lavfi", "-i", "testsrc=size=64x48:rate=10:duration=2",
            "-f", "lavfi", "-i", "sine=frequency=440:duration=2",
            "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest",
        ])
        .arg(&out)
        .status()
        .expect("spawn ffmpeg");
    assert!(st.success());

    let now = "2026-12-01T00:00:00Z".to_string();
    let project = nexusvl_recorder::project::Project {
        schema_version: 1,
        id: "e4e2e".into(),
        title: "e4e2e".into(),
        created_at: now.clone(),
        updated_at: now,
        source: nexusvl_recorder::project::ProjectSource {
            kind: "display".into(),
            source_id: Some("display:0".into()),
            source_title: None,
            crop: None,
        },
        capture: nexusvl_recorder::project::ProjectCapture {
            fps: 10,
            width: 64,
            height: 48,
            scale_factor: 1.0,
            captured_system_audio: false,
            captured_microphone: false,
            captured_camera: false,
            tracks_cursor: false,
        },
        files: nexusvl_recorder::project::ProjectFiles {
            screen: Some("screen.mp4".into()),
            camera: None,
            cursor: None,
            annotations: None,
            meta: None,
            thumbnail: None,
        },
        timeline: nexusvl_recorder::project::Timeline {
            duration_ms: 2000,
            segments: vec![nexusvl_recorder::project::TimelineSegment {
                id: "s1".into(),
                start_ms: 0,
                end_ms: 2000,
                enabled: true,
            }],
        },
        editor_state: Default::default(),
    };
    std::fs::write(
        dir.join("project.json"),
        serde_json::to_string_pretty(&project).unwrap(),
    )
    .unwrap();
}

/// Decode one frame of `video` at `at_secs` to 8-bit gray.
fn frame_gray(video: &Path, at_secs: f64) -> Vec<u8> {
    let ff = ffmpeg().expect("ffmpeg required for e2e");
    let o = std::process::Command::new(ff)
        .args([
            "-hide_banner", "-v", "error", "-ss", &format!("{at_secs:.3}"),
            "-i",
        ])
        .arg(video)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "gray", "-"])
        .output()
        .expect("spawn ffmpeg frame extract");
    assert!(o.status.success(), "frame extract failed");
    o.stdout
}

// ------------------------------------------------------ evidence output
// W-ED-E4D-PARITY-EVIDENCE: when NEXUSVL_E4_EVIDENCE_DIR is set, each
// parity run writes <case>_metrics.json + <case>_preview.png /
// <case>_export.png / <case>_diff.png (abs-diff ×4) next to the report.

fn evidence_dir() -> Option<PathBuf> {
    std::env::var("NEXUSVL_E4_EVIDENCE_DIR").ok().map(PathBuf::from)
}

/// Encode a gray frame to PNG through ffmpeg (keeps the artifact real,
/// no image crate needed).
fn gray_png(gray: &[u8], w: usize, h: usize, path: &Path) {
    use std::io::Write;
    let ff = ffmpeg().expect("ffmpeg required for evidence png");
    let mut child = std::process::Command::new(ff)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "rawvideo", "-pix_fmt", "gray",
            "-s", &format!("{w}x{h}"), "-i", "-",
            "-frames:v", "1",
        ])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("spawn ffmpeg png encode");
    child
        .stdin
        .as_mut()
        .expect("ffmpeg stdin")
        .write_all(gray)
        .expect("write gray frame");
    let st = child.wait().expect("wait ffmpeg png");
    assert!(st.success(), "ffmpeg png encode failed for {}", path.display());
}

/// |a-b| amplified ×4 (clamped) — makes sub-threshold drift visible.
fn diff_x4(a: &[u8], b: &[u8]) -> Vec<u8> {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| ((*x as i32 - *y as i32).abs() * 4).min(255) as u8)
        .collect()
}

fn rgba_to_gray(rgba: &[u8]) -> Vec<u8> {
    rgba
        .chunks_exact(4)
        .map(|p| ((77 * p[0] as u32 + 150 * p[1] as u32 + 29 * p[2] as u32) >> 8) as u8)
        .collect()
}

/// Split into `n x n` cells; return per-cell mean gray. Robust to the
/// nearest-vs-bilinear scaler difference between preview and ffmpeg.
fn cell_means(gray: &[u8], w: usize, h: usize, n: usize) -> Vec<f64> {
    let cw = w.div_ceil(n).max(1);
    let ch = h.div_ceil(n).max(1);
    let mut out = Vec::new();
    for gy in 0..n {
        for gx in 0..n {
            let mut sum = 0u64;
            let mut cnt = 0u64;
            for y in gy * ch..((gy + 1) * ch).min(h) {
                for x in gx * cw..((gx + 1) * cw).min(w) {
                    sum += gray[y * w + x] as u64;
                    cnt += 1;
                }
            }
            out.push(if cnt > 0 { sum as f64 / cnt as f64 } else { 0.0 });
        }
    }
    out
}

/// Shared parity assertions for one layout variant. `fill_crop` selects
/// the expected structure: letterbox keeps background bars, cover fills
/// the whole canvas with source content.
fn assert_preview_export_parity(
    tmp: &Path,
    proj: &Path,
    doc: RenderDocument,
    name: &str,
    fill_crop: bool,
) {
    // Export the same document through the real ffmpeg path.
    let out_mp4 = tmp.join(name);
    let rep = nexusvl_editor_engine::export_headless(&ExportRequest {
        project_dir: Some(proj.to_path_buf()),
        document: Some(doc.clone()),
        output_path: out_mp4.clone(),
        overwrite: true,
        ffmpeg_path: None,
        ffprobe_path: None,
    })
    .expect("export_headless");
    assert!(rep.ok, "export failed: {:?}", rep.warnings);
    let doc_bg = doc.canvas.background.clone();

    // Preview the same document through the real decode path.
    let mut session = PreviewSession::open(PreviewOpenRequest {
        project_dir: proj.to_path_buf(),
        document: doc,
        ffmpeg_path: None,
        ffprobe_path: None,
        annotations: None,
        captions: None,
        surface: None,
    })
    .expect("preview open");
    let st = session.state();
    let (cw, ch, _fps) = st.canvas;

    // Canvas dims must equal the encoded output dims.
    let fp = ffprobe().expect("ffprobe required for e2e");
    let info = nexusvl_editor_engine::media::ffmpeg::probe(&fp, &out_mp4).expect("probe out");
    assert_eq!((info.width, info.height), (cw, ch), "preview/export canvas mismatch");

    // Same output instant on both paths.
    let frame = session.render_at(500).expect("preview render_at(500)");
    assert_eq!((frame.width, frame.height), (cw, ch));
    let prev_gray = rgba_to_gray(&frame.rgba);
    let exp_gray = frame_gray(&out_mp4, 0.5);
    assert_eq!(prev_gray.len(), exp_gray.len(), "gray frame sizes differ");

    let (w, h) = (cw as usize, ch as usize);
    let bg = bg_luma(&doc_bg);
    let cells = 8usize;
    let pm = cell_means(&prev_gray, w, h, cells);
    let em = cell_means(&exp_gray, w, h, cells);
    let cell_deltas: Vec<f64> = pm.iter().zip(&em).map(|(a, b)| (a - b).abs()).collect();
    let max_cell_diff = cell_deltas.iter().cloned().fold(0.0f64, f64::max);
    let mean_cell_diff = cell_deltas.iter().sum::<f64>() / cell_deltas.len() as f64;

    // Layout-structure metrics (computed before asserts so the evidence
    // artifact is written even when a parity assertion fails).
    let row_mean = |g: &[u8], y: usize| -> f64 {
        g[y * w..y * w + w].iter().map(|&v| v as f64).sum::<f64>() / w as f64
    };
    let top_prev = row_mean(&prev_gray, 0);
    let top_exp = row_mean(&exp_gray, 0);
    let bot_prev = row_mean(&prev_gray, h - 1);
    let bot_exp = row_mean(&exp_gray, h - 1);
    let mid_prev = row_mean(&prev_gray, h / 2);
    let mid_exp = row_mean(&exp_gray, h / 2);
    let corner_delta = (pm[0] - em[0]).abs();

    // ---- evidence artifact (NEXUSVL_E4_EVIDENCE_DIR) ----
    if let Some(dir) = evidence_dir() {
        std::fs::create_dir_all(&dir).unwrap();
        let prefix = name.trim_end_matches(".mp4");
        gray_png(&prev_gray, w, h, &dir.join(format!("{prefix}_preview.png")));
        gray_png(&exp_gray, w, h, &dir.join(format!("{prefix}_export.png")));
        gray_png(&diff_x4(&prev_gray, &exp_gray), w, h, &dir.join(format!("{prefix}_diff.png")));
        let metrics = serde_json::json!({
            "case": prefix,
            "layout": if fill_crop { "screen-fill-crop" } else { "screen-center" },
            "aspect": "1:1",
            "timestamp_ms": 500,
            "canvas": { "w": cw, "h": ch, "fps": st.canvas.2 },
            "export_mp4": { "w": info.width, "h": info.height },
            "dims_match": (info.width, info.height) == (cw, ch),
            "cell_mean_luma": {
                "grid": cells,
                "mean_abs_delta": mean_cell_diff,
                "max_abs_delta": max_cell_diff,
                "preview": pm,
                "export": em,
            },
            "structure": {
                "background_luma": bg,
                "top_row": { "preview": top_prev, "export": top_exp },
                "bottom_row": { "preview": bot_prev, "export": bot_exp },
                "mid_row": { "preview": mid_prev, "export": mid_exp },
                "corner_cell_delta": corner_delta,
                "fill_crop": fill_crop,
            },
            "tolerance": { "mean_cell_diff_max": 18.0, "max_cell_diff_max": 48.0 },
            "gpu_overlay_features": cfg!(all(feature = "wgpu", feature = "glyphon")),
            "note": "preview blits nearest-neighbor, export scales in ffmpeg — cell-mean luma is the parity metric; GPU overlay parity is proven pixel-exact by preview_overlay_matches_export_compositor_pixels",
        });
        std::fs::write(
            dir.join(format!("{prefix}_metrics.json")),
            serde_json::to_string_pretty(&metrics).unwrap(),
        )
        .unwrap();
    }

    assert!(
        mean_cell_diff < 18.0 && max_cell_diff < 48.0,
        "preview vs export cell-mean drift too large: mean={mean_cell_diff:.1} max={max_cell_diff:.1}"
    );

    // Layout structure: letterbox keeps background bars top/bottom;
    // fill-crop covers the whole canvas with content.
    if fill_crop {
        // Cover: no guaranteed background bar — corners carry source
        // pixels on BOTH paths. Compare corner cells instead of bars.
        assert!(
            corner_delta < 48.0,
            "fill-crop corner mismatch prev={:.0} exp={:.0}",
            pm[0], em[0]
        );
    } else {
        // Letterbox: top+bottom bars are canvas background on both paths.
        assert!(
            (top_prev - bg).abs() < 24.0 && (top_exp - bg).abs() < 24.0,
            "letterbox top bar must be background: prev={top_prev:.0} exp={top_exp:.0} bg={bg:.0}"
        );
        assert!(
            (bot_prev - bg).abs() < 24.0 && (bot_exp - bg).abs() < 24.0,
            "letterbox bottom bar must be background"
        );
        // Center rows carry the source picture (differ from background).
        assert!(
            (mid_prev - bg).abs() > 12.0 && (mid_exp - bg).abs() > 12.0,
            "center must hold picture content"
        );
    }
}

/// BT.601 luma of a `#RRGGBB` canvas background (0.0 on parse failure —
/// the fixture default is black anyway).
fn bg_luma(hex: &str) -> f64 {
    let h = hex.trim_start_matches('#');
    if h.len() < 6 {
        return 0.0;
    }
    let r = u32::from_str_radix(&h[0..2], 16).unwrap_or(0);
    let g = u32::from_str_radix(&h[2..4], 16).unwrap_or(0);
    let b = u32::from_str_radix(&h[4..6], 16).unwrap_or(0);
    // BT.601 luma on the same 0..255 scale as the gray frames.
    ((77 * r + 150 * g + 29 * b) / 256) as f64
}

/// E4 nit 3: letterbox parity — 4:3 screen into 1:1 canvas via aspect
/// override, `screen-center` template. Preview render vs encoded export.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_preview_matches_export_letterbox() {
    if ffmpeg().is_none() || ffprobe().is_none() {
        eprintln!("skip: no ffmpeg/ffprobe");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = nexusvl_editor_engine::contract::build_render_document(&resolved);
    // Larger canvas so the evidence frames are readable; aspect 1:1
    // anchors on width → 320x320 square.
    doc.canvas.width = 320;
    doc.canvas.height = 240;
    doc.export.aspect = Some("1:1".into()); // 4:3 source → square canvas
    doc.export.layout_template = Some("screen-center".into());

    assert_preview_export_parity(tmp.path(), &proj, doc, "letterbox.mp4", false);
}

/// E4 nit 3: cover-crop parity — same aspect mismatch but
/// `screen-fill-crop` fills the canvas by cropping the source.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_preview_matches_export_fill_crop() {
    if ffmpeg().is_none() || ffprobe().is_none() {
        eprintln!("skip: no ffmpeg/ffprobe");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = nexusvl_editor_engine::contract::build_render_document(&resolved);
    doc.canvas.width = 320;
    doc.canvas.height = 240;
    doc.export.aspect = Some("1:1".into());
    doc.export.layout_template = Some("screen-fill-crop".into());

    assert_preview_export_parity(tmp.path(), &proj, doc, "fillcrop.mp4", true);
}

/// W-075: the preview decodes a clip's audio through the effect chain, so
/// an audio effect is audible here and not only on export.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn preview_audio_effect_chain_changes_the_pcm() {
    use nexusvl_editor_engine::preview::{AudioDecoder, FfmpegAudioDecoder};
    let Some(ff) = ffmpeg() else {
        panic!("ffmpeg required for this test");
    };
    let tmp = tempfile::tempdir().unwrap();
    let wav = tmp.path().join("tone.wav");
    let st = std::process::Command::new(&ff)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&wav)
        .status()
        .unwrap();
    assert!(st.success(), "tone fixture failed");

    let rms = |v: &[f32]| -> f64 {
        if v.is_empty() {
            return 0.0;
        }
        (v.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / v.len() as f64).sqrt()
    };

    let mut plain = FfmpegAudioDecoder::new(&ff, &wav);
    let mut filtered = FfmpegAudioDecoder::new_with_chain(&ff, &wav, "highpass=f=8000");
    let a = plain.decode_span(0, 500).unwrap();
    let b = filtered.decode_span(0, 500).unwrap();
    assert!(!a.is_empty() && !b.is_empty(), "both decoders must return audio");
    // A 440 Hz tone through an 8 kHz high-pass must be far quieter.
    assert!(
        rms(&b) < rms(&a) * 0.2,
        "the high-pass must quiet the tone: plain {} filtered {}",
        rms(&a),
        rms(&b)
    );
}
