//! E1-T7 golden/integration: real ffmpeg end-to-end export.
//!
//! Ignored by default — requires `ffmpeg`/`ffprobe` on PATH (or the
//! recorder's bundled-tool lookup). Run with:
//! `cargo test -p nexusvl-editor-engine --features cli -- --ignored`

use nexusvl_editor_engine::contract::build_render_document;
use nexusvl_editor_engine::{
    export_headless, load_project, ExportJob, ExportRequest, JobState, ParityGrade, RendererBackend,
};
use nexusvl_recorder::project::{
    EditorState, Project, ProjectCapture, ProjectFiles, ProjectSource, Timeline, TimelineSegment,
};
use std::path::Path;
use std::process::Command;

fn ffmpeg() -> Option<std::path::PathBuf> {
    nexusvl_recorder::find_ffmpeg()
}

/// Build a minimal R4 project: `secs`-second test-pattern screen.mp4 + manifest.
fn make_project(dir: &Path) {
    make_project_secs(dir, 2)
}

fn make_project_secs(dir: &Path, secs: u32) {
    make_project_av(dir, 64, 48, 10, secs)
}

/// Parametrized fixture: `secs`-second testsrc+sine at `w`x`h`@`fps`.
/// `-preset veryfast` keeps fixture creation cheap at 1080p; output content
/// is unaffected (testsrc is synthetic).
fn make_project_av(dir: &Path, w: u32, h: u32, fps: u32, secs: u32) {
    let ff = ffmpeg().expect("ffmpeg required for e2e");
    let out = dir.join("screen.mp4");
    let vsrc = format!("testsrc=size={w}x{h}:rate={fps}:duration={secs}");
    let asrc = format!("sine=frequency=440:duration={secs}");
    let st = Command::new(&ff)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "lavfi", "-i", vsrc.as_str(),
            "-f", "lavfi", "-i", asrc.as_str(),
            "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p",
            "-c:a", "aac", "-shortest",
        ])
        .arg(&out)
        .status()
        .expect("spawn ffmpeg");
    assert!(st.success());
    assert!(out.is_file() && out.metadata().unwrap().len() > 500);

    let now = "2026-12-01T00:00:00Z".to_string();
    let project = Project {
        schema_version: 1,
        id: "e2e".into(),
        title: "e2e".into(),
        created_at: now.clone(),
        updated_at: now,
        source: ProjectSource {
            kind: "display".into(),
            source_id: Some("display:0".into()),
            source_title: None,
            crop: None,
        },
        capture: ProjectCapture {
            fps,
            width: w,
            height: h,
            scale_factor: 1.0,
            captured_system_audio: false,
            captured_microphone: false,
            captured_camera: false,
            tracks_cursor: false,
        },
        files: ProjectFiles {
            screen: Some("screen.mp4".into()),
            camera: None,
            cursor: None,
            annotations: None,
            meta: None,
            thumbnail: None,
        },
        timeline: Timeline {
            duration_ms: secs as i64 * 1_000,
            segments: vec![TimelineSegment {
                id: "s1".into(),
                start_ms: 0,
                end_ms: secs as i64 * 1_000,
                enabled: true,
            }],
        },
        editor_state: EditorState::default(),
    };
    std::fs::write(
        dir.join("project.json"),
        serde_json::to_string_pretty(&project).unwrap(),
    )
    .unwrap();
}

#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn export_headless_produces_valid_mp4() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    assert_eq!(doc.canvas.width, 64);
    assert_eq!(doc.canvas.height, 48);

    let out = tmp.path().join("out.mp4");
    let rep = export_headless(&ExportRequest {
        project_dir: Some(proj.clone()),
        document: Some(doc.clone()),
        output_path: out.clone(),
        overwrite: true,
        ffmpeg_path: None,
        ffprobe_path: None,
    })
    .expect("export_headless");

    assert!(rep.ok);
    assert_eq!(rep.document_rev.len(), 64, "sha256 hex document_rev");
    assert_eq!(rep.renderer.backend, RendererBackend::FfmpegFilter);
    assert_eq!(rep.renderer.parity_grade, ParityGrade::Approximate);
    // Encoder-layer fallbacks are legitimate (hw probe → sw); renderer
    // layer must stay clean.
    assert!(
        rep.fallbacks.iter().all(|f| f.layer == "encoder"),
        "unexpected renderer fallback: {:?}",
        rep.fallbacks
    );
    assert!(rep.command.iter().any(|a| a.contains("libx264")));
    assert!(out.is_file() && out.metadata().unwrap().len() > 500);

    // ffprobe: h264 video + aac audio, ~2s.
    if let Some(fp) = nexusvl_recorder::encoder::find_ffprobe() {
        let o = Command::new(fp)
            .args([
                "-hide_banner", "-v", "error",
                "-show_entries", "stream=codec_type,codec_name:format=duration",
                "-of", "default=noprint_wrappers=1",
            ])
            .arg(&out)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&o.stdout);
        assert!(text.contains("codec_name=h264"), "h264 video: {text}");
        assert!(text.contains("codec_name=aac"), "aac audio: {text}");
        let dur: f64 = text
            .lines()
            .find_map(|l| l.strip_prefix("duration=").and_then(|v| v.parse().ok()))
            .unwrap_or(0.0);
        assert!((1.5..=2.5).contains(&dur), "duration {dur}s ≈ 2s");
    }
}

/// E5: preset resolution drives output canvas + metadata + thumbnail.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn export_with_preset_metadata_and_thumbnail() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    doc.export.preset_id = "mp4-720p30-draft".into();
    doc.export.metadata = Some(nexusvl_editor_engine::ExportMetadata {
        title: "E5 preset test".into(),
        artist: "NexusVL".into(),
        comment: String::new(),
    });
    doc.export.thumbnail = Some(nexusvl_editor_engine::ExportThumbnail {
        enabled: true,
        at_ms: 500,
        path: None,
    });
    // N1 regression: input-doc rev must equal report.document_rev even
    // though the preset writeback mutates canvas/export mid-export.
    let rev_in = doc.revision();

    let out = tmp.path().join("preset.mp4");
    let rep = export_headless(&ExportRequest {
        project_dir: Some(proj.clone()),
        document: Some(doc),
        output_path: out.clone(),
        overwrite: true,
        ffmpeg_path: None,
        ffprobe_path: None,
    })
    .expect("export_headless preset");

    assert!(rep.ok);
    assert_eq!(rep.document_rev, rev_in, "preset writeback must not change document_rev");
    // Preset canvas: 1280x720 (§2.2 mp4-720p30-draft).
    assert_eq!(rep.layout.canvas.w, 1280);
    assert_eq!(rep.layout.canvas.h, 720);
    assert_eq!(rep.layout.aspect, "16:9");
    // Encoder report is populated; sw fallback acceptable on this machine.
    assert!(!rep.encoder.effective.is_empty());
    // Metadata: title + artist + encoder written.
    assert!(rep.metadata.written.iter().any(|k| k == "title"));
    assert!(rep.metadata.written.iter().any(|k| k == "encoder"));
    // Thumbnail: poster.jpg next to output.
    let thumb = rep.thumbnail.expect("thumbnail report");
    let thumb_path = Path::new(thumb.path.as_deref().unwrap());
    assert!(thumb_path.is_file() && thumb_path.metadata().unwrap().len() > 500);
    assert!(out.is_file());

    // ffprobe: output is really 1280x720.
    if let Some(fp) = nexusvl_recorder::encoder::find_ffprobe() {
        let o = Command::new(fp)
            .args([
                "-hide_banner", "-v", "error",
                "-select_streams", "v:0",
                "-show_entries", "stream=width,height",
                "-of", "csv=p=0",
            ])
            .arg(&out)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&o.stdout);
        assert!(text.contains("1280") && text.contains("720"), "preset canvas: {text}");
    }
}

/// E5 §4: job lifecycle — progress events, completed state, report.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn export_job_reports_progress_and_completes() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    let out = tmp.path().join("job.mp4");
    let mut job = ExportJob::new(ExportRequest {
        project_dir: Some(proj.clone()),
        document: Some(doc),
        output_path: out.clone(),
        overwrite: true,
        ffmpeg_path: None,
        ffprobe_path: None,
    });

    let mut states = Vec::new();
    let mut max_pct = 0.0f64;
    let st = job.run(&mut |p| {
        states.push(p.state);
        max_pct = max_pct.max(p.percent);
    });
    assert_eq!(st, JobState::Completed);
    assert_eq!(job.state, JobState::Completed);
    assert!(states.contains(&JobState::Encoding), "states: {states:?}");
    assert!(states.contains(&JobState::Completed));
    assert!(max_pct > 50.0, "progress should advance, max {max_pct}");
    assert!(job.report().is_some());
    assert!(!job.document_rev.is_empty());
    assert!(out.is_file());

    // Thumbnail disabled for speed of second run? No — retry reuses the
    // same request; it must succeed again (attempt counter increments).
    let st2 = job.retry(None);
    assert_eq!(st2, JobState::Completed);
    assert_eq!(job.attempt, 2);
}

/// E5 §4.2/§4.3: cancel mid-export → no partial output, temp cleaned.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn export_job_cancel_leaves_no_partial_output() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project_secs(&proj, 30); // long enough to still be encoding at cancel

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    let out = tmp.path().join("cancel.mp4");
    let mut job = ExportJob::new(ExportRequest {
        project_dir: Some(proj.clone()),
        document: Some(doc),
        output_path: out.clone(),
        overwrite: true,
        ffmpeg_path: None,
        ffprobe_path: None,
    });
    let token = job.cancel_handle();
    // Cancel shortly after start — should land mid-encode for a 30s source.
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        token.store(true, std::sync::atomic::Ordering::Relaxed);
    });

    let st = job.run(&mut |_| {});
    assert_eq!(st, JobState::Cancelled, "expected cancelled, got {st:?}");
    assert!(!out.exists(), "partial output must not be published");
    // No temp file left behind.
    let leftovers: Vec<_> = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains("nexusvl-tmp"))
        .collect();
    assert!(leftovers.is_empty(), "temp leftovers: {leftovers:?}");
}

// ---------------------------------------------------------------------------
// E2: cursor overlay + zoom (ARCH-wede2accept)
// ---------------------------------------------------------------------------

/// Point `files.cursor` at `cursor.json` inside the project dir.
fn attach_cursor(proj: &Path) {
    let pj = proj.join("project.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&pj).unwrap()).unwrap();
    v["files"]["cursor"] = serde_json::json!("cursor.json");
    std::fs::write(&pj, serde_json::to_string_pretty(&v).unwrap()).unwrap();
}

fn write_cursor(proj: &Path, samples_json: &str) {
    let body = format!(
        r#"{{"version":1,"captureRect":{{"x":0,"y":0,"w":64,"h":48}},"scaleFactor":1.0,"samples":[{samples_json}]}}"#
    );
    std::fs::write(proj.join("cursor.json"), body).unwrap();
    attach_cursor(proj);
}

/// Replace timeline segments (camelCase wire keys, ms, src timeline).
fn set_segments(proj: &Path, segs: &[(i64, i64, bool)]) {
    let pj = proj.join("project.json");
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&pj).unwrap()).unwrap();
    let arr: Vec<serde_json::Value> = segs
        .iter()
        .enumerate()
        .map(|(i, (s, e, en))| {
            serde_json::json!({"id": format!("s{i}"), "startMs": s, "endMs": e, "enabled": en})
        })
        .collect();
    v["timeline"]["segments"] = serde_json::Value::Array(arr);
    let total: i64 = segs.iter().filter(|s| s.2).map(|s| s.1 - s.0).sum();
    v["timeline"]["durationMs"] = serde_json::json!(total);
    std::fs::write(&pj, serde_json::to_string_pretty(&v).unwrap()).unwrap();
}

/// Decode one frame to gray rawvideo for pixel-diff assertions.
fn frame_gray(video: &Path, at_secs: f64) -> Vec<u8> {
    let ff = ffmpeg().expect("ffmpeg required for e2e");
    let o = Command::new(ff)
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

fn diff_count(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len(), "frame sizes differ");
    a.iter().zip(b.iter()).filter(|(x, y)| (**x as i32 - **y as i32).abs() > 24).count()
}

fn export_doc(tmp: &Path, proj: &Path, doc: nexusvl_editor_engine::RenderDocument, name: &str)
    -> nexusvl_editor_engine::ExportReport
{
    export_headless(&ExportRequest {
        project_dir: Some(proj.to_path_buf()),
        document: Some(doc),
        output_path: tmp.join(name),
        overwrite: true,
        ffmpeg_path: None,
        ffprobe_path: None,
    })
    .expect("export_headless")
}

/// E2-T9 acceptance: cursor sprite + click pulse land in the output pixels.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_cursor_overlay_draws_sprite_and_pulse() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);
    // Cursor parked at canvas center; down/up at 0.5s/0.6s → one pulse.
    write_cursor(
        &proj,
        r#"{"t":0.2,"x":0.5,"y":0.5,"kind":"move"},
           {"t":0.5,"x":0.5,"y":0.5,"kind":"down"},
           {"t":0.6,"x":0.5,"y":0.5,"kind":"up"},
           {"t":1.8,"x":0.5,"y":0.5,"kind":"move"}"#,
    );

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    assert!(doc.tracks.cursor.enabled, "cursor.json present → track enabled");

    let rep = export_doc(tmp.path(), &proj, doc.clone(), "cursor_on.mp4");
    assert!(rep.ok, "warnings: {:?}", rep.warnings);
    let ci = rep.cursor.expect("cursor report");
    assert!(ci.samples >= 3, "samples remapped: {}", ci.samples);
    assert_eq!(ci.pulses, 1, "one down/up pair → one pulse");
    assert!(ci.frames > 0);
    assert!(rep.fallbacks.iter().all(|f| f.layer != "cursor"), "{:?}", rep.fallbacks);

    // Same document with the track disabled → pixel-diff proves the sprite.
    let mut off = doc;
    off.tracks.cursor.enabled = false;
    let rep_off = export_doc(tmp.path(), &proj, off, "cursor_off.mp4");
    assert!(rep_off.ok);
    assert!(rep_off.cursor.is_none());

    let a = frame_gray(&tmp.path().join("cursor_on.mp4"), 1.0);
    let b = frame_gray(&tmp.path().join("cursor_off.mp4"), 1.0);
    let d = diff_count(&a, &b);
    assert!(d > 50, "cursor sprite must change pixels, diff={d}");
}

/// E2-T6/T7: auto-follow zoom emits zoompan segments and changes pixels.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_zoom_auto_follow_zooms_output() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);
    // Cursor pinned right-of-center → outside deadzone → zoom engages.
    write_cursor(
        &proj,
        r#"{"t":0.1,"x":0.85,"y":0.5,"kind":"move"},
           {"t":0.6,"x":0.85,"y":0.5,"kind":"move"},
           {"t":1.1,"x":0.85,"y":0.5,"kind":"move"},
           {"t":1.6,"x":0.85,"y":0.5,"kind":"move"},
           {"t":1.9,"x":0.85,"y":0.5,"kind":"move"}"#,
    );

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    doc.tracks.zoom = nexusvl_editor_engine::document::ZoomTrack::auto_follow();

    let rep = export_doc(tmp.path(), &proj, doc.clone(), "zoom_on.mp4");
    assert!(rep.ok, "warnings: {:?}", rep.warnings);
    let zi = rep.zoom.expect("zoom report");
    assert!(!zi.static_view, "auto-follow on edge cursor must zoom");
    assert!(zi.segments > 0, "zoompan segments emitted: {zi:?}");

    let mut off = doc;
    off.tracks.zoom.enabled = false;
    let rep_off = export_doc(tmp.path(), &proj, off, "zoom_off.mp4");
    assert!(rep_off.ok);

    // Zoomed content differs strongly from the flat render.
    let a = frame_gray(&tmp.path().join("zoom_on.mp4"), 1.5);
    let b = frame_gray(&tmp.path().join("zoom_off.mp4"), 1.5);
    let d = diff_count(&a, &b);
    assert!(d > 500, "zoom must change many pixels, diff={d}");
}

/// E2-T5/R3.1: move-only cursor track → zero pulses, export unaffected.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_move_only_cursor_no_pulses() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);
    write_cursor(
        &proj,
        r#"{"t":0.2,"x":0.2,"y":0.3,"kind":"move"},
           {"t":1.0,"x":0.8,"y":0.7,"kind":"move"},
           {"t":1.8,"x":0.4,"y":0.6,"kind":"move"}"#,
    );

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    let rep = export_doc(tmp.path(), &proj, doc, "move_only.mp4");
    assert!(rep.ok, "warnings: {:?}", rep.warnings);
    let ci = rep.cursor.expect("cursor report");
    assert_eq!(ci.pulses, 0, "move-only track must produce no pulses");
    assert!(ci.samples >= 3);
}

/// E2 acceptance: missing cursor.json → warning + export still succeeds.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_missing_cursor_json_warns_and_exports() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);
    attach_cursor(&proj); // referenced but never written

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    assert!(!doc.tracks.cursor.enabled, "missing file → track stays off");

    let rep = export_doc(tmp.path(), &proj, doc, "no_cursor.mp4");
    assert!(rep.ok, "export must succeed without cursor: {:?}", rep.warnings);
    assert!(rep.cursor.is_none());
    assert!(
        rep.warnings.iter().any(|w| w.to_lowercase().contains("cursor")),
        "expected cursor warning, got {:?}", rep.warnings
    );
    assert!(tmp.path().join("no_cursor.mp4").is_file());
}

/// E2 §5.3: segment cuts remap cursor samples — no drift across the gap.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_multi_segment_cursor_remap_no_drift() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project_secs(&proj, 3);
    // Keep [0,1s] and [2,3s], drop the middle second.
    set_segments(&proj, &[(0, 1_000, true), (1_000, 2_000, false), (2_000, 3_000, true)]);
    // Samples: one in each kept segment + one inside the removed gap.
    write_cursor(
        &proj,
        r#"{"t":0.5,"x":0.3,"y":0.4,"kind":"move"},
           {"t":1.5,"x":0.9,"y":0.9,"kind":"move"},
           {"t":2.5,"x":0.7,"y":0.2,"kind":"move"}"#,
    );

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    assert_eq!(doc.timeline.segments.len(), 3);
    let rep = export_doc(tmp.path(), &proj, doc, "segments.mp4");
    assert!(rep.ok, "warnings: {:?}", rep.warnings);
    let ci = rep.cursor.expect("cursor report");
    // t=1.5s sits inside the disabled gap → dropped; 0.5s and 2.5s remap.
    assert_eq!(ci.samples, 2, "gap sample must be dropped, got {}", ci.samples);
    // Output is 2s (two 1s segments), not 3s.
    assert_eq!(rep.duration_ms, 2_000);
}

// ---------------------------------------------------------------------------
// E3-A: captions SRT burn + report counts (ARCH-wede3implspec §E3-C/D)
// ---------------------------------------------------------------------------

/// E3 §E3-D: an SRT cue burns via the ASS fallback and lands in
/// `report.captions` counts; pixels differ from a no-caption export.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_captions_srt_burns_and_counts() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);
    std::fs::write(
        proj.join("captions.srt"),
        "1\n00:00:00,500 --> 00:00:01,500\nHELLO\n",
    )
    .unwrap();

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    // Baseline: no captions.
    let rep_plain = export_doc(tmp.path(), &proj, doc.clone(), "plain.mp4");
    assert!(rep_plain.ok);
    assert_eq!(rep_plain.captions.total, 0);

    doc.tracks.captions.enabled = true;
    doc.tracks.captions.file = Some("captions.srt".into());
    doc.tracks.captions.format = Some("srt".into());
    let rep = export_doc(tmp.path(), &proj, doc, "caps.mp4");
    assert!(rep.ok, "warnings: {:?}", rep.warnings);
    assert_eq!(rep.captions.total, 1, "{:?}", rep.captions);
    assert_eq!(rep.captions.rendered, 1, "{:?}", rep.captions);
    assert_eq!(rep.captions.skipped, 0);
    assert_eq!(rep.captions.format.as_deref(), Some("srt"));

    // Frame at 1.0s sits inside the cue window → caption pixels present.
    let a = frame_gray(&tmp.path().join("caps.mp4"), 1.0);
    let b = frame_gray(&tmp.path().join("plain.mp4"), 1.0);
    assert!(diff_count(&a, &b) > 0, "caption burn produced no pixel diff");
    // Outside the cue (1.8s) frames must be identical again.
    let a2 = frame_gray(&tmp.path().join("caps.mp4"), 1.8);
    let b2 = frame_gray(&tmp.path().join("plain.mp4"), 1.8);
    assert_eq!(diff_count(&a2, &b2), 0, "caption leaked outside its window");
}

/// N1 regression: `report.document_rev` equals `revision()` of the INPUT
/// document even when an export preset resolves different canvas/layout.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_document_rev_stable_across_preset() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    doc.export.preset_id = "mp4-720p30-draft".into();
    let rev_input = doc.revision();
    let rep = export_doc(tmp.path(), &proj, doc, "preset.mp4");
    assert!(rep.ok, "warnings: {:?}", rep.warnings);
    assert_eq!(
        rep.document_rev, rev_input,
        "document_rev must be the stable input-document snapshot"
    );
}

/// F1 regression: cancel → retry reaches Completed (fresh cancel token).
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_export_job_cancel_then_retry_completes() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project_secs(&proj, 30);

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    let out = tmp.path().join("retry.mp4");
    let mut job = ExportJob::new(ExportRequest {
        project_dir: Some(proj.clone()),
        document: Some(doc),
        output_path: out.clone(),
        overwrite: true,
        ffmpeg_path: None,
        ffprobe_path: None,
    });
    let token = job.cancel_handle();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        token.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    assert_eq!(job.run(&mut |_| {}), JobState::Cancelled);

    // Retry must escape the sticky cancel and complete the export.
    let st = job.retry(None);
    assert_eq!(st, JobState::Completed, "retry after cancel: {st:?} err={:?}", job.error);
    assert!(out.is_file() && out.metadata().unwrap().len() > 500);
}

// ---------------------------------------------------------------------------
// E3-B: GPU compositor export (wgpu+glyphon features; capability-adaptive)
// ---------------------------------------------------------------------------

/// E3-B/D5/D6: `render.mode=gpu_compositor` on annotations+captions exports
/// through the wgpu overlay when an adapter exists; otherwise the export
/// still succeeds via the honest ASS fallback with a recorded FallbackEntry.
/// Either way overlay pixels must land and report counts must be populated.
#[cfg(all(feature = "wgpu", feature = "glyphon"))]
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries + GPU adapter"]
fn e2e_gpu_overlay_annotations_and_captions() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let gpu_ok = nexusvl_editor_engine::export::gpu_overlay::available();
    eprintln!("gpu adapter available: {gpu_ok}");

    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);
    std::fs::write(
        proj.join("annotations.json"),
        r##"{"version":1,"items":[{"id":"b1","kind":"box","startMs":0,"endMs":2000,
            "x":0.0,"y":0.0,"w":0.5,"h":1.0,"text":"","color":"#FF0000",
            "opacity":1.0,"strokePx":0,"fontSizePx":0,"filled":true}]}"##,
    )
    .unwrap();
    std::fs::write(
        proj.join("captions.srt"),
        "1\n00:00:00,500 --> 00:00:01,500\nGPUCAP\n",
    )
    .unwrap();

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    let gpu_mode = nexusvl_editor_engine::document::TrackRender {
        mode: nexusvl_editor_engine::document::RenderMode::GpuCompositor,
        fallback: Some(nexusvl_editor_engine::document::RenderMode::AssOverlay),
        ..Default::default()
    };
    doc.tracks.annotations.enabled = true;
    doc.tracks.annotations.file = Some("annotations.json".into());
    doc.tracks.annotations.render = Some(gpu_mode.clone());
    doc.tracks.captions.enabled = true;
    doc.tracks.captions.file = Some("captions.srt".into());
    doc.tracks.captions.format = Some("srt".into());
    doc.tracks.captions.render = Some(gpu_mode);

    let rep_plain = export_doc(tmp.path(), &proj, {
        let mut d = doc.clone();
        d.tracks.annotations.enabled = false;
        d.tracks.captions.enabled = false;
        d
    }, "gpu_plain.mp4");
    assert!(rep_plain.ok);

    let rep = export_doc(tmp.path(), &proj, doc, "gpu_on.mp4");
    assert!(rep.ok, "warnings: {:?}", rep.warnings);

    // Counts populated on whichever path ran.
    assert_eq!(rep.annotations.rendered, 1, "{:?}", rep.annotations);
    assert_eq!(rep.captions.rendered, 1, "{:?}", rep.captions);

    if gpu_ok {
        assert_eq!(
            rep.renderer.backend,
            RendererBackend::GpuCompositor,
            "adapter present → GPU path must run: {:?}",
            rep.renderer
        );
        assert!(
            rep.fallbacks.iter().all(|f| f.layer != "renderer"),
            "no renderer fallback expected with adapter: {:?}",
            rep.fallbacks
        );
    } else {
        assert_eq!(rep.renderer.backend, RendererBackend::FfmpegFilter);
        assert!(
            rep.fallbacks.iter().any(|f| f.layer == "renderer"),
            "no adapter → honest ASS fallback must be recorded: {:?}",
            rep.fallbacks
        );
    }

    // Overlay pixels land regardless of backend: frame at 1.0s inside both
    // the box (full duration) and caption cue windows.
    let a = frame_gray(&tmp.path().join("gpu_on.mp4"), 1.0);
    let b = frame_gray(&tmp.path().join("gpu_plain.mp4"), 1.0);
    assert!(diff_count(&a, &b) > 0, "gpu/ass overlay produced no pixel diff");
}

/// E3-B S0: same document rendered through the ASS (CPU) overlay path and
/// the wgpu/glyphon GPU path — frame-level parity report. Text rasters
/// differ by design (libass vs glyphon), so the bound is loose; the test
/// asserts the exports differ where overlays live and prints stats.
#[cfg(all(feature = "wgpu", feature = "glyphon"))]
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries + GPU adapter"]
fn e2e_gpu_cpu_overlay_parity() {
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let gpu_ok = nexusvl_editor_engine::export::gpu_overlay::available();
    eprintln!("gpu adapter available: {gpu_ok}");

    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);
    std::fs::write(
        proj.join("annotations.json"),
        r##"{"version":1,"items":[
            {"id":"b1","kind":"box","startMs":0,"endMs":2000,
             "x":0.0,"y":0.0,"w":0.5,"h":1.0,"text":"","color":"#FF0000",
             "opacity":1.0,"strokePx":0,"fontSizePx":0,"filled":true},
            {"id":"t1","kind":"text","startMs":200,"endMs":1800,
             "x":0.1,"y":0.1,"w":0.0,"h":0.0,"text":"PARITY",
             "color":"#FFFFFF","opacity":1.0,"strokePx":0,"fontSizePx":12,"filled":false}
        ]}"##,
    )
    .unwrap();
    std::fs::write(
        proj.join("captions.srt"),
        "1\n00:00:00,500 --> 00:00:01,500\nGPUCAP\n",
    )
    .unwrap();

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    let mode = |m| nexusvl_editor_engine::document::TrackRender {
        mode: m,
        fallback: Some(nexusvl_editor_engine::document::RenderMode::AssOverlay),
        ..Default::default()
    };
    for d in [&mut doc] {
        d.tracks.annotations.enabled = true;
        d.tracks.annotations.file = Some("annotations.json".into());
        d.tracks.captions.enabled = true;
        d.tracks.captions.file = Some("captions.srt".into());
        d.tracks.captions.format = Some("srt".into());
    }
    doc.tracks.annotations.render = Some(mode(nexusvl_editor_engine::document::RenderMode::AssOverlay));
    doc.tracks.captions.render = Some(mode(nexusvl_editor_engine::document::RenderMode::AssOverlay));

    let rep_cpu = export_doc(tmp.path(), &proj, doc.clone(), "parity_cpu.mp4");
    assert!(rep_cpu.ok, "cpu export failed: {:?}", rep_cpu.warnings);
    assert_eq!(rep_cpu.renderer.backend, RendererBackend::FfmpegFilter);

    doc.tracks.annotations.render =
        Some(mode(nexusvl_editor_engine::document::RenderMode::GpuCompositor));
    doc.tracks.captions.render =
        Some(mode(nexusvl_editor_engine::document::RenderMode::GpuCompositor));
    let rep_gpu = export_doc(tmp.path(), &proj, doc, "parity_gpu.mp4");
    assert!(rep_gpu.ok, "gpu export failed: {:?}", rep_gpu.warnings);
    if let Some(dir) = std::env::var_os("NXV_DUMP_FRAMES").map(std::path::PathBuf::from) {
        std::fs::create_dir_all(&dir).unwrap();
        for v in ["parity_cpu.mp4", "parity_gpu.mp4"] {
            std::fs::copy(tmp.path().join(v), dir.join(v)).unwrap();
        }
    }
    if gpu_ok {
        assert_eq!(
            rep_gpu.renderer.backend,
            RendererBackend::GpuCompositor,
            "adapter present → GPU path must run: {:?}",
            rep_gpu.renderer
        );
    } else {
        // No adapter → honest ASS fallback: frames must be ~identical.
        assert_eq!(rep_gpu.renderer.backend, RendererBackend::FfmpegFilter);
    }

    // Frame-level sanity for the GPU export:
    //  (a) not frozen — the source is testsrc (moves every frame);
    //  (b) temporally aligned — each output frame matches the source at
    //      the SAME timestamp better than at ±0.4s (overlay regions are
    //      excluded by comparing luma over the whole frame: overlays are
    //      static so they cancel in the comparison only if aligned);
    //  (c) parity metric vs the ASS path is REPORTED, not gated — ASS is
    //      the documented approximation (GpuCompositor is the E4 parity
    //      reference), and at 64x48 test canvas the overlay coverage is
    //      large enough that rasterizer differences dominate raw diff.
    let dump = std::env::var_os("NXV_DUMP_FRAMES").map(std::path::PathBuf::from);
    let src_video = proj.join("screen.mp4");
    let mut total_diff = 0usize;
    let mut total_px = 0usize;
    for t in [0.3f64, 0.75, 1.25] {
        if let Some(dir) = &dump {
            std::fs::create_dir_all(dir).unwrap();
            for (tag, v) in [("cpu", "parity_cpu.mp4"), ("gpu", "parity_gpu.mp4")] {
                let ff = ffmpeg().unwrap();
                let out = Command::new(ff)
                    .args([
                        "-hide_banner", "-v", "error", "-y", "-ss", &format!("{t:.3}"),
                        "-i",
                    ])
                    .arg(tmp.path().join(v))
                    .args(["-frames:v", "1"])
                    .arg(dir.join(format!("{tag}_{t:.2}.png")))
                    .output()
                    .unwrap();
                assert!(out.status.success());
            }
        }
        let a = frame_gray(&tmp.path().join("parity_cpu.mp4"), t);
        let b = frame_gray(&tmp.path().join("parity_gpu.mp4"), t);
        let d = diff_count(&a, &b);
        let mean: f64 = a
            .iter()
            .zip(&b)
            .map(|(x, y)| (*x as f64 - *y as f64).abs())
            .sum::<f64>()
            / a.len() as f64;
        eprintln!("t={t:.2} diff_px={} mean_abs={mean:.2}", d);
        total_diff += d;
        total_px += a.len();

        if gpu_ok {
            // (a)+(b): GPU frame at t must be closer to the source at t
            // than to the source half a second away — catches frozen
            // video and gross A/V sync drift.
            let g = frame_gray(&tmp.path().join("parity_gpu.mp4"), t);
            let s_same = frame_gray(&src_video, t);
            let s_late = frame_gray(&src_video, t + 0.4);
            let d_same: u64 = g.iter().zip(&s_same).map(|(x, y)| (*x as i64 - *y as i64).unsigned_abs()).sum();
            let d_late: u64 = g.iter().zip(&s_late).map(|(x, y)| (*x as i64 - *y as i64).unsigned_abs()).sum();
            eprintln!("  align t={t:.2} same={d_same} late={d_late}");
            assert!(
                d_same < d_late,
                "gpu frame at {t}s matches shifted source better — timing drift"
            );
        }
    }
    let frac = total_diff as f64 / total_px as f64;
    eprintln!("parity: gpu_ok={gpu_ok} diff_frac={frac:.4}");
    if gpu_ok {
        // Sanity bound only: overlay coverage at this canvas size is
        // large and glyphon≠libass by design — S1 owns tightening this
        // into a perceptual-diff grade.
        assert!(frac < 0.60, "gpu/cpu overlay parity broke catastrophically: {frac}");
        assert!(total_diff > 0, "gpu and cpu overlays produced identical frames — suspicious");
    } else {
        // Fallback → same ASS path → near-identical frames.
        assert!(frac < 0.001, "fallback should match cpu path: {frac}");
    }
}

/// S0 diagnostic: render the GPU overlay .mov standalone so its container
/// timing can be probed with ffprobe (the export tempdir is deleted).
#[cfg(all(feature = "wgpu", feature = "glyphon"))]
#[test]
#[ignore = "GPU probe — writes gpu_overlay_probe.mov under NXV_DUMP_FRAMES"]
fn e2e_gpu_overlay_mov_timing() {
    use nexusvl_editor_engine::export::gpu_overlay::{render_overlay, OverlayInput};
    use nexusvl_editor_engine::layout::CanvasLayoutTransform;
    use nexusvl_recorder::project::{AnnotationDocument, ProjectAnnotation, ProjectAnnotationKind};
    use std::time::Duration;

    let ff = ffmpeg().expect("ffmpeg required");
    let dir = std::env::var_os("NXV_DUMP_FRAMES")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("nxv-gpu-probe"));
    std::fs::create_dir_all(&dir).unwrap();
    let ann = AnnotationDocument {
        version: 1,
        items: vec![ProjectAnnotation {
            id: "b1".into(),
            kind: ProjectAnnotationKind::Box,
            start_ms: 0,
            end_ms: Some(2000),
            x: 0.0, y: 0.0, w: 0.5, h: 1.0,
            text: String::new(),
            color: "#FF0000".into(),
            opacity: 1.0,
            stroke_px: 0,
            font_size_px: 0,
            filled: true,
        }],
    };
    let input = OverlayInput {
        canvas_w: 64,
        canvas_h: 48,
        annotations: Some(&ann),
        annotation_transform: CanvasLayoutTransform::fit(64, 48, 64, 48),
        captions: None,
    };
    // Optional perf probe: NXV_PROBE_W/H/FPS/FRAMES/DURATION_MS scale the
    // render (defaults keep the 64x48 timing check small and fast).
    let env_u32 = |k: &str, d: u32| {
        std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
    };
    let (w, h) = (env_u32("NXV_PROBE_W", 64), env_u32("NXV_PROBE_H", 48));
    let fps = env_u32("NXV_PROBE_FPS", 10);
    let frames = env_u32("NXV_PROBE_FRAMES", 20) as usize;
    let input = OverlayInput {
        annotation_transform: CanvasLayoutTransform::fit(w, h, w, h),
        canvas_w: w,
        canvas_h: h,
        ..input
    };
    let out = dir.join("gpu_overlay_probe.mov");
    let t0 = std::time::Instant::now();
    render_overlay(&ff, &input, frames, fps, &out, Duration::from_secs(600), None)
        .expect("render_overlay");
    let el = t0.elapsed();
    eprintln!(
        "wrote {} — {}x{} @{}fps, {} frames in {:?} ({:.1} fps render, {:.2} ms/frame)",
        out.display(), w, h, fps, frames, el,
        frames as f64 / el.as_secs_f64(),
        el.as_secs_f64() * 1000.0 / frames as f64,
    );
}

// ---------------------------------------------------------------------------
// W-070-E3B-S1-PREP: perceptual parity grade + long-render perf probes.
// Both stay opt-in: #[ignore]d, GPU features only, real exports via ffmpeg.
// ---------------------------------------------------------------------------

#[cfg(all(feature = "wgpu", feature = "glyphon"))]
/// Mean of `key:`-prefixed floats (or `All:` for ssim) across ffmpeg
/// stats_file lines; `inf` parses as 99.0.
fn grade_metric(stderr_and_stdout: &str, key: &str) -> f64 {
    let mut vals = Vec::new();
    for line in stderr_and_stdout.lines() {
        if let Some(pos) = line.find(key) {
            let rest = &line[pos + key.len()..];
            let tok: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == 'i' || *c == 'n' || *c == 'f')
                .collect();
            if let Ok(v) = tok.parse::<f64>() {
                vals.push(if tok == "inf" { 99.0 } else { v });
            }
        }
    }
    assert!(!vals.is_empty(), "no '{key}' stats lines in ffmpeg output");
    vals.iter().sum::<f64>() / vals.len() as f64
}

#[cfg(all(feature = "wgpu", feature = "glyphon"))]
/// Run ffmpeg `filter` (ssim/psnr stats_file=-) over two videos → mean score.
fn ffmpeg_grade(a: &Path, b: &Path, filter: &str, key: &str) -> f64 {
    let ff = ffmpeg().expect("ffmpeg required for e2e");
    let o = Command::new(ff)
        .args(["-hide_banner", "-v", "error", "-i"])
        .arg(a)
        .args(["-i"])
        .arg(b)
        .args(["-lavfi", filter])
        .args(["-f", "null", "-"])
        .output()
        .expect("spawn ffmpeg grade");
    assert!(
        o.status.success(),
        "grade {filter} failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    grade_metric(&text, key)
}

#[cfg(all(feature = "wgpu", feature = "glyphon"))]
fn srt_ts(ms: i64) -> String {
    let (h, rem) = (ms / 3_600_000, ms % 3_600_000);
    let (m, rem) = (rem / 60_000, rem % 60_000);
    let (s, milli) = (rem / 1_000, rem % 1_000);
    format!("{h:02}:{m:02}:{s:02},{milli:03}")
}

#[cfg(all(feature = "wgpu", feature = "glyphon"))]
/// Overlay fixtures scaled to the canvas: one box + one text annotation
/// spanning the whole timeline, captions every ~`step_ms`.
fn write_overlay_fixtures(proj: &Path, font_px: u32, end_ms: i64, step_ms: i64) {
    std::fs::write(
        proj.join("annotations.json"),
        format!(
            r##"{{"version":1,"items":[
                {{"id":"b1","kind":"box","startMs":0,"endMs":{end_ms},
                 "x":0.05,"y":0.05,"w":0.4,"h":0.4,"text":"","color":"#FF0000",
                 "opacity":1.0,"strokePx":0,"fontSizePx":0,"filled":true}},
                {{"id":"t1","kind":"text","startMs":0,"endMs":{end_ms},
                 "x":0.1,"y":0.6,"w":0.0,"h":0.0,"text":"OVERLAY",
                 "color":"#FFFFFF","opacity":1.0,"strokePx":0,"fontSizePx":{font_px},"filled":false}}
            ]}}"##
        ),
    )
    .unwrap();
    let mut srt = String::new();
    let mut n = 1i64;
    let mut t = 0i64;
    while t + step_ms / 2 < end_ms {
        srt.push_str(&format!(
            "{n}\n{} --> {}\nCAP{n}\n\n",
            srt_ts(t),
            srt_ts(t + step_ms * 3 / 4)
        ));
        n += 1;
        t += step_ms;
    }
    std::fs::write(proj.join("captions.srt"), srt).unwrap();
}

#[cfg(all(feature = "wgpu", feature = "glyphon"))]
fn overlay_doc(proj: &Path) -> nexusvl_editor_engine::RenderDocument {
    let resolved = load_project(proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    let mode = |m| nexusvl_editor_engine::document::TrackRender {
        mode: m,
        fallback: Some(nexusvl_editor_engine::document::RenderMode::AssOverlay),
        ..Default::default()
    };
    doc.tracks.annotations.enabled = true;
    doc.tracks.annotations.file = Some("annotations.json".into());
    doc.tracks.captions.enabled = true;
    doc.tracks.captions.file = Some("captions.srt".into());
    doc.tracks.captions.format = Some("srt".into());
    doc.tracks.annotations.render =
        Some(mode(nexusvl_editor_engine::document::RenderMode::AssOverlay));
    doc.tracks.captions.render =
        Some(mode(nexusvl_editor_engine::document::RenderMode::AssOverlay));
    doc
}

/// S1-PREP (a): perceptual-diff parity grade GPU-vs-CPU on a realistic
/// canvas (default 1280x720@30, NXV_S1_W/H/FPS/SECONDS to scale). Grades the
/// two full exports with ffmpeg `ssim`/`psnr` and gates on documented
/// thresholds — glyphon≠libass rasterization is expected, so the bar is
/// "visually equivalent", not bit-identical.
///
/// Thresholds (measured 2026-12 farm run, RTX-class adapter, 720p30 6s):
///   SSIM_All = 0.9780, PSNR_avg = 29.57 dB → bars set at 0.90 / 28 dB
///   no GPU adapter → identical ASS fallback → SSIM ≥ 0.999
#[cfg(all(feature = "wgpu", feature = "glyphon"))]
#[test]
#[ignore = "GPU parity grade — NXV_S1_W/H/FPS/SECONDS canvas + ffmpeg SSIM/PSNR"]
fn e2e_gpu_cpu_parity_grade() {
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let gpu_ok = nexusvl_editor_engine::export::gpu_overlay::available();
    eprintln!("gpu adapter available: {gpu_ok}");
    let env_u32 = |k: &str, d: u32| {
        std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
    };
    let (w, h) = (env_u32("NXV_S1_W", 1280), env_u32("NXV_S1_H", 720));
    let fps = env_u32("NXV_S1_FPS", 30);
    let secs = env_u32("NXV_S1_SECONDS", 6);
    let end_ms = secs as i64 * 1_000;

    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project_av(&proj, w, h, fps, secs);
    let font_px = (h / 45).max(14);
    write_overlay_fixtures(&proj, font_px, end_ms, end_ms / 3);

    let doc = overlay_doc(&proj);

    let rep_cpu = export_doc(tmp.path(), &proj, doc.clone(), "grade_cpu.mp4");
    assert!(rep_cpu.ok, "cpu export failed: {:?}", rep_cpu.warnings);
    assert_eq!(rep_cpu.renderer.backend, RendererBackend::FfmpegFilter);

    let mut gdoc = doc;
    gdoc.tracks.annotations.render =
        Some(nexusvl_editor_engine::document::TrackRender {
            mode: nexusvl_editor_engine::document::RenderMode::GpuCompositor,
            fallback: Some(nexusvl_editor_engine::document::RenderMode::AssOverlay),
            ..Default::default()
        });
    gdoc.tracks.captions.render = gdoc.tracks.annotations.render.clone();
    let rep_gpu = export_doc(tmp.path(), &proj, gdoc, "grade_gpu.mp4");
    assert!(rep_gpu.ok, "gpu export failed: {:?}", rep_gpu.warnings);
    if let Some(dir) = std::env::var_os("NXV_DUMP_FRAMES").map(std::path::PathBuf::from) {
        std::fs::create_dir_all(&dir).unwrap();
        for v in ["grade_cpu.mp4", "grade_gpu.mp4"] {
            std::fs::copy(tmp.path().join(v), dir.join(v)).unwrap();
        }
    }
    if gpu_ok {
        assert_eq!(rep_gpu.renderer.backend, RendererBackend::GpuCompositor);
    } else {
        assert_eq!(rep_gpu.renderer.backend, RendererBackend::FfmpegFilter);
    }

    let a = tmp.path().join("grade_cpu.mp4");
    let b = tmp.path().join("grade_gpu.mp4");
    let ssim = ffmpeg_grade(&a, &b, "ssim=stats_file=-", "All:");
    let psnr = ffmpeg_grade(&a, &b, "psnr=stats_file=-", "psnr_avg:");
    eprintln!("grade {w}x{h}@{fps} {secs}s gpu_ok={gpu_ok}: SSIM={ssim:.4} PSNR={psnr:.2}dB");
    if gpu_ok {
        // Documented S1 bar: visually equivalent overlays (rasterizer
        // differences are sub-perceptual at this canvas size).
        assert!(ssim >= 0.90, "SSIM {ssim:.4} below S1 bar 0.90");
        assert!(psnr >= 28.0, "PSNR {psnr:.2}dB below S1 bar 28dB");
    } else {
        assert!(ssim >= 0.999, "fallback must be identical: SSIM {ssim:.4}");
    }
}

/// S1-PREP (b): long-render perf probe — ≥60s 1080p30 timeline (default
/// 62s, NXV_PERF_SECONDS to shrink), overlay active for the whole duration.
/// Exports the same doc through the CPU ASS-overlay path and the GPU
/// compositor path and reports wall fps + ms/frame for each.
#[cfg(all(feature = "wgpu", feature = "glyphon"))]
#[test]
#[ignore = "long-render perf probe — NXV_PERF_W/H/FPS/SECONDS, CPU-vs-GPU overlay"]
fn e2e_gpu_overlay_perf_long() {
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let gpu_ok = nexusvl_editor_engine::export::gpu_overlay::available();
    let env_u32 = |k: &str, d: u32| {
        std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
    };
    let (w, h) = (env_u32("NXV_PERF_W", 1920), env_u32("NXV_PERF_H", 1080));
    let fps = env_u32("NXV_PERF_FPS", 30);
    let secs = env_u32("NXV_PERF_SECONDS", 62);
    let frames = secs as u64 * fps as u64;
    eprintln!("perf probe: {w}x{h}@{fps} {secs}s ({frames} frames) gpu_ok={gpu_ok}");

    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project_av(&proj, w, h, fps, secs);
    let end_ms = secs as i64 * 1_000;
    write_overlay_fixtures(&proj, (h / 45).max(20), end_ms, 4_000);

    let doc = overlay_doc(&proj);
    // Fast encode isolates overlay-path cost: ultrafast + draft CRF on
    // both legs so encoder differences don't pollute the comparison.
    let mut base = doc;
    base.export.encoder_preset = "ultrafast".into();
    base.export.quality = Some("draft".into());

    let t0 = std::time::Instant::now();
    let rep_cpu = export_doc(tmp.path(), &proj, base.clone(), "perf_cpu.mp4");
    let cpu_el = t0.elapsed();
    assert!(rep_cpu.ok, "cpu export failed: {:?}", rep_cpu.warnings);
    assert_eq!(rep_cpu.renderer.backend, RendererBackend::FfmpegFilter);
    eprintln!(
        "cpu overlay: {} frames in {:?} → {:.1} fps, {:.2} ms/frame",
        frames, cpu_el,
        frames as f64 / cpu_el.as_secs_f64(),
        cpu_el.as_secs_f64() * 1000.0 / frames as f64,
    );

    if gpu_ok {
        let mut gdoc = base;
        gdoc.tracks.annotations.render =
            Some(nexusvl_editor_engine::document::TrackRender {
                mode: nexusvl_editor_engine::document::RenderMode::GpuCompositor,
                fallback: Some(nexusvl_editor_engine::document::RenderMode::AssOverlay),
                ..Default::default()
            });
        gdoc.tracks.captions.render = gdoc.tracks.annotations.render.clone();
        let t0 = std::time::Instant::now();
        let rep_gpu = export_doc(tmp.path(), &proj, gdoc, "perf_gpu.mp4");
        let gpu_el = t0.elapsed();
        assert!(rep_gpu.ok, "gpu export failed: {:?}", rep_gpu.warnings);
        assert_eq!(rep_gpu.renderer.backend, RendererBackend::GpuCompositor);
        eprintln!(
            "gpu overlay: {} frames in {:?} → {:.1} fps, {:.2} ms/frame",
            frames, gpu_el,
            frames as f64 / gpu_el.as_secs_f64(),
            gpu_el.as_secs_f64() * 1000.0 / frames as f64,
        );
        if let Some(dir) = std::env::var_os("NXV_DUMP_FRAMES").map(std::path::PathBuf::from) {
            std::fs::create_dir_all(&dir).unwrap();
            for v in ["perf_cpu.mp4", "perf_gpu.mp4"] {
                std::fs::copy(tmp.path().join(v), dir.join(v)).unwrap();
            }
        }
    } else {
        eprintln!("gpu overlay: SKIPPED (no adapter) — cpu leg only");
    }
}

// ---------------------------------------------------------------------------
// W-ED-E5L: layout templates / social aspects / C3 camera-slot precedence
// ---------------------------------------------------------------------------

/// ffprobe video stream dims → (w,h).
fn probe_dims(video: &Path) -> (u32, u32) {
    let fp = nexusvl_recorder::encoder::find_ffprobe().expect("ffprobe required");
    let o = Command::new(fp)
        .args([
            "-hide_banner", "-v", "error",
            "-select_streams", "v:0",
            "-show_entries", "stream=width,height",
            "-of", "csv=p=0",
        ])
        .arg(video)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&o.stdout);
    let mut it = text.trim().split(',');
    let w: u32 = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    let h: u32 = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    (w, h)
}

/// E5L-C: aspect + resolution resolve to the real output canvas.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_social_aspects_produce_correct_canvas() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    // (aspect, resolution, expected canvas, expected aspect label)
    let cases: &[(&str, Option<(u32, u32)>, (u32, u32), &str)] = &[
        ("9:16", Some((270, 480)), (270, 480), "9:16"),
        ("1:1", Some((270, 270)), (270, 270), "1:1"),
        ("4:5", Some((216, 270)), (216, 270), "4:5"),
        // Aspect alone (anchor rule): 1:1 keeps doc width → 64x64.
        ("1:1", None, (64, 64), "1:1"),
    ];
    for (i, (aspect, res, want_canvas, want_label)) in cases.iter().enumerate() {
        let resolved = load_project(&proj).expect("load_project");
        let mut doc = build_render_document(&resolved);
        doc.export.aspect = Some((*aspect).to_string());
        doc.export.resolution = res.map(|(w, h)| nexusvl_editor_engine::ExportResolution { w, h });
        let rev_in = doc.revision();
        let name = format!("aspect_{i}.mp4");
        let rep = export_doc(tmp.path(), &proj, doc, &name);
        assert!(rep.ok, "aspect {aspect} export failed: {:?}", rep.warnings);
        assert_eq!(
            (rep.layout.canvas.w, rep.layout.canvas.h),
            *want_canvas,
            "aspect {aspect} canvas"
        );
        assert_eq!(rep.layout.aspect, *want_label, "aspect {aspect} label");
        assert_eq!(rep.document_rev, rev_in, "rev stability aspect {aspect}");
        assert_eq!(probe_dims(&tmp.path().join(&name)), *want_canvas);
    }
}

/// E5L-A/accept §2: a social preset must change the REAL rendered canvas —
/// not just report metadata. `mp4-square-1080` → 1080x1080 + aspect 1:1.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_preset_drives_real_social_canvas() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    doc.export.preset_id = "mp4-square-1080".into();
    let rev_in = doc.revision();

    let rep = export_doc(tmp.path(), &proj, doc, "preset_square.mp4");
    assert!(rep.ok, "preset export failed: {:?}", rep.warnings);
    assert_eq!((rep.layout.canvas.w, rep.layout.canvas.h), (1080, 1080));
    assert_eq!(rep.layout.aspect, "1:1");
    assert_eq!(rep.layout.template, "screen-center");
    assert_eq!(rep.document_rev, rev_in, "N1 rev stability across preset");
    assert_eq!(probe_dims(&tmp.path().join("preset_square.mp4")), (1080, 1080));
}

/// W-ED-PRESETS-CATALOG: the 4:5 preset must produce a real 1080x1350
/// canvas (spec §135 ffprobe check) and carry its layout template into
/// the report.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_preset_4x5_drives_real_canvas() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    doc.export.preset_id = "mp4-4x5-1080x1350".into();
    let rev_in = doc.revision();

    let rep = export_doc(tmp.path(), &proj, doc, "preset_4x5.mp4");
    assert!(rep.ok, "4:5 preset export failed: {:?}", rep.warnings);
    assert_eq!((rep.layout.canvas.w, rep.layout.canvas.h), (1080, 1350));
    assert_eq!(rep.layout.aspect, "4:5");
    assert_eq!(rep.layout.template, "screen-center");
    assert_eq!(rep.document_rev, rev_in, "N1 rev stability across preset");
    assert_eq!(probe_dims(&tmp.path().join("preset_4x5.mp4")), (1080, 1350));
}

/// E5L/C3: template-owned camera slot overrides explicit camera.layout —
/// warning + structured FallbackEntry, camera still renders, safe-margin
/// clamp warning surfaces, rev stays stable.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_layout_template_stack_c3_warning() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let ff = ffmpeg().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);
    // Camera clip: small testsrc, video-only is fine for the overlay input.
    let cam = proj.join("camera.mp4");
    let st = Command::new(&ff)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "lavfi", "-i", "testsrc=size=32x24:rate=10:duration=2",
            "-c:v", "libx264", "-pix_fmt", "yuv420p",
        ])
        .arg(&cam)
        .status()
        .unwrap();
    assert!(st.success());

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    doc.export.resolution = Some(nexusvl_editor_engine::ExportResolution { w: 270, h: 480 });
    doc.export.layout_template = Some("screen-top-camera-bottom".into());
    doc.export.safe_margin_pct = 0.5; // over MAX 0.2 → clamp warning
    doc.tracks.camera.enabled = true;
    doc.tracks.camera.file = Some("camera.mp4".into());
    doc.tracks.camera.layout = nexusvl_editor_engine::CameraLayout::TopLeft;
    doc.tracks.camera.layout_explicit = true; // as if parsed from JSON
    let rev_in = doc.revision();

    let rep = export_doc(tmp.path(), &proj, doc, "stack.mp4");
    assert!(rep.ok, "stack export failed: {:?}", rep.warnings);
    assert_eq!(rep.layout.template, "screen-top-camera-bottom");
    assert_eq!((rep.layout.canvas.w, rep.layout.canvas.h), (270, 480));
    assert_eq!(rep.layout.aspect, "9:16");
    // C3: explicit camera.layout ignored → warning + structured fallback.
    assert!(
        rep.warnings.iter().any(|w| w.contains("camera.layout ignored by layoutTemplate")),
        "warnings: {:?}", rep.warnings
    );
    assert!(
        rep.fallbacks.iter().any(|f| f.layer == "layout" && f.requested == "camera.layout"),
        "fallbacks: {:?}", rep.fallbacks
    );
    // safeMarginPct 0.5 → clamped to 0.2 with warning.
    assert!(
        rep.warnings.iter().any(|w| w.contains("safeMarginPct") && w.contains("clamped")),
        "warnings: {:?}", rep.warnings
    );
    assert_eq!(rep.document_rev, rev_in);
    assert_eq!(probe_dims(&tmp.path().join("stack.mp4")), (270, 480));
}

/// E5L: blur-bg-fill degrades to screen-center with a structured fallback —
/// never a crash.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_blur_bg_fill_falls_back_cleanly() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    doc.export.layout_template = Some("blur-bg-fill".into());

    let rep = export_doc(tmp.path(), &proj, doc, "blur.mp4");
    assert!(rep.ok, "blur fallback export failed: {:?}", rep.warnings);
    assert_eq!(rep.layout.template, "screen-center");
    assert!(
        rep.fallbacks.iter().any(|f| f.layer == "layout" && f.requested == "blur-bg-fill"),
        "fallbacks: {:?}", rep.fallbacks
    );
    assert!(tmp.path().join("blur.mp4").is_file());
}

/// E5L-D: safeMarginPct lifts caption bottom margin — captions.srt +
/// margin exports cleanly (pixel position verified by unit-level ASS math;
/// here we assert the export path consumes the bumped styles without error).
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_safe_margin_with_captions_exports() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);
    std::fs::write(
        proj.join("captions.srt"),
        "1\n00:00:00,000 --> 00:00:01,500\nHello safe margin\n",
    )
    .unwrap();

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    doc.tracks.captions.enabled = true;
    doc.tracks.captions.file = Some("captions.srt".into());
    doc.export.resolution = Some(nexusvl_editor_engine::ExportResolution { w: 270, h: 480 });
    doc.export.safe_margin_pct = 0.15; // inside clamp range → no warning

    let rep = export_doc(tmp.path(), &proj, doc, "safe.mp4");
    assert!(rep.ok, "safe-margin export failed: {:?}", rep.warnings);
    assert_eq!(rep.captions.rendered, 1, "{:?}", rep.captions);
    assert!(
        !rep.warnings.iter().any(|w| w.contains("safeMarginPct")),
        "in-range margin must not warn: {:?}", rep.warnings
    );
}

// ---------------------------------------------------------------------------
// W-070-E2: v2 media layers → ffmpeg overlay chain + amix audio bus
// ---------------------------------------------------------------------------

/// Mean gray value of a rect inside a WxH gray rawvideo frame.
fn region_mean(frame: &[u8], w: usize, x: usize, y: usize, rw: usize, rh: usize) -> f64 {
    let mut sum = 0u64;
    let mut n = 0u64;
    for yy in y..(y + rh).min(frame.len() / w) {
        for xx in x..(x + rw).min(w) {
            sum += frame[yy * w + xx] as u64;
            n += 1;
        }
    }
    sum as f64 / n.max(1) as f64
}

/// v2 layers end-to-end: two timed video overlays at different z-positions
/// plus an audio bed — real ffmpeg must composite pixels and mix audio.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_layers_overlay_and_audio_mix() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let ff = ffmpeg().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj); // 64x48 @10fps, 2s testsrc + 440Hz sine

    // Layer fixtures: solid red (top-left quadrant, full duration), solid
    // blue (bottom-right quadrant, second half only), 880Hz wav bed.
    let mk = |name: &str, src: &str, extra: &[&str]| {
        let out = proj.join(name);
        let st = Command::new(&ff)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", src])
            .args(extra)
            .arg(&out)
            .status()
            .unwrap();
        assert!(st.success(), "fixture {name} failed");
    };
    mk("red.mp4", "color=c=red:size=16x12:rate=10:duration=2", &["-c:v", "libx264", "-pix_fmt", "yuv420p"]);
    mk("blue.mp4", "color=c=blue:size=16x12:rate=10:duration=2", &["-c:v", "libx264", "-pix_fmt", "yuv420p"]);
    mk("vo.wav", "sine=frequency=880:duration=2", &["-c:a", "pcm_s16le"]);

    // layers.json — z-order: red (bottom) → blue (top) → audio bed.
    std::fs::write(
        proj.join("layers.json"),
        r##"{"version":1,"layers":[
            {"id":"L-red","kind":"video","enabled":true,"clips":[
                {"id":"cr","source":{"file":"red.mp4"},"srcInMs":0,"srcOutMs":2000,
                 "timelineStartMs":0,"transform":{"x":0,"y":0,"w":16,"h":12}}]},
            {"id":"L-blue","kind":"video","enabled":true,"clips":[
                {"id":"cb","source":{"file":"blue.mp4"},"srcInMs":0,"srcOutMs":1000,
                 "timelineStartMs":1000,"transform":{"x":48,"y":36,"w":16,"h":12}}]},
            {"id":"L-vo","kind":"audio","enabled":true,"clips":[
                {"id":"ca","source":{"file":"vo.wav"},"srcInMs":0,"srcOutMs":2000,
                 "timelineStartMs":0,"gainDb":-6}]}
        ]}"##,
    )
    .unwrap();

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    assert_eq!(doc.tracks.layers.len(), 3, "layers.json must flow into the doc");

    // Baseline: same document with layers stripped → no overlays/mix.
    let mut plain_doc = doc.clone();
    plain_doc.tracks.layers.clear();
    let rep_plain = export_doc(tmp.path(), &proj, plain_doc, "layers_plain.mp4");
    assert!(rep_plain.ok, "plain export failed: {:?}", rep_plain.warnings);
    assert!(rep_plain.layers.is_none(), "no layers → no layers report");

    let rep = export_doc(tmp.path(), &proj, doc, "layers_on.mp4");
    assert!(rep.ok, "layers export failed: {:?}", rep.warnings);
    let li = rep.layers.expect("layers report");
    assert_eq!((li.layers, li.clips, li.skipped), (3, 3, 0), "{li:?}");

    // Filter graph sanity: overlay enable windows + amix bus in argv.
    let cmd = rep.command.join(" ");
    assert!(cmd.contains("overlay="), "no overlay in argv: {cmd}");
    assert!(cmd.contains("enable='between(t,0.000,2.000)'"), "red window: {cmd}");
    assert!(cmd.contains("enable='between(t,1.000,2.000)'"), "blue window: {cmd}");
    assert!(cmd.contains("amix=inputs=2"), "screen+vo amix: {cmd}");
    assert!(cmd.contains("alimiter"), "alimiter missing: {cmd}");
    assert!(cmd.contains("volume=-6.00dB"), "gainDb→volume: {cmd}");

    // Pixels: red covers top-left 16x12 whole time; blue covers
    // bottom-right 16x12 only during [1s,2s].
    let red_luma = region_mean(&frame_gray(&tmp.path().join("layers_on.mp4"), 0.5), 64, 0, 0, 16, 12);
    let red_base = region_mean(&frame_gray(&tmp.path().join("layers_plain.mp4"), 0.5), 64, 0, 0, 16, 12);
    // Red luma ≈ 76 (0.299·255); testsrc background there ≈ 65 — assert the
    // red signature landed, not just "some diff".
    assert!(
        (55.0..=95.0).contains(&red_luma) && red_luma > red_base + 5.0,
        "red overlay must land top-left: on={red_luma} plain={red_base}"
    );
    // Outside overlays the frames must be (near-)identical.
    let mid_on = region_mean(&frame_gray(&tmp.path().join("layers_on.mp4"), 0.5), 64, 30, 20, 20, 12);
    let mid_off = region_mean(&frame_gray(&tmp.path().join("layers_plain.mp4"), 0.5), 64, 30, 20, 20, 12);
    assert!(
        (mid_on - mid_off).abs() < 8.0,
        "non-overlay region must match: on={mid_on} plain={mid_off}"
    );
    // Blue window: absent at 0.5s, present at 1.5s — same-time baselines
    // (testsrc animates, so cross-time compares are meaningless).
    let plain_early = frame_gray(&tmp.path().join("layers_plain.mp4"), 0.5);
    let plain_late = frame_gray(&tmp.path().join("layers_plain.mp4"), 1.5);
    let br_early = region_mean(&frame_gray(&tmp.path().join("layers_on.mp4"), 0.5), 64, 48, 36, 16, 12);
    let br_late = region_mean(&frame_gray(&tmp.path().join("layers_on.mp4"), 1.5), 64, 48, 36, 16, 12);
    let br_base_e = region_mean(&plain_early, 64, 48, 36, 16, 12);
    let br_base_l = region_mean(&plain_late, 64, 48, 36, 16, 12);
    assert!(
        (br_early - br_base_e).abs() < 15.0,
        "blue must NOT show at 0.5s: on={br_early} plain={br_base_e}"
    );
    // Blue luma ≈ 29 (0.114·255) — assert the blue signature at 1.5s.
    assert!(
        (15.0..=45.0).contains(&br_late) && br_late < br_base_l - 15.0,
        "blue must show at 1.5s: on={br_late} plain={br_base_l}"
    );
}

/// v2 caps + speed render: layer-cap sheds bottom layer + warning; a
/// speed=2 clip now renders via setpts (no longer skipped/warned).
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_layers_caps_and_speed_render() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let ff = ffmpeg().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    let out = proj.join("v.mp4");
    let st = Command::new(&ff)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "lavfi", "-i", "color=c=green:size=8x8:rate=10:duration=2",
            "-c:v", "libx264", "-pix_fmt", "yuv420p",
        ])
        .arg(&out)
        .status()
        .unwrap();
    assert!(st.success());

    // 9 enabled video layers (> MAX_LAYERS=8) → bottom one shed + warning.
    // L8's clip has speed=2 → still renders (setpts), no skip.
    let mut layers = String::new();
    for i in 0..9 {
        let speed = if i == 8 { 2.0 } else { 1.0 };
        let src_out = if i == 8 { 2000 } else { 500 };
        if i > 0 {
            layers.push(',');
        }
        layers.push_str(&format!(
            r#"{{"id":"L{i}","kind":"video","enabled":true,"clips":[{{"id":"c{i}","source":{{"file":"v.mp4"}},"srcInMs":0,"srcOutMs":{src_out},"timelineStartMs":{},"speed":{speed}}}]}}"#,
            i * 100
        ));
    }
    std::fs::write(
        proj.join("layers.json"),
        format!(r#"{{"version":1,"layers":[{layers}]}}"#),
    )
    .unwrap();

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    let rep = export_doc(tmp.path(), &proj, doc, "caps.mp4");
    assert!(rep.ok, "caps export failed: {:?}", rep.warnings);
    let li = rep.layers.expect("layers report");
    // Top 8 layers kept by the cap; L0's clip shed (1 skip). L8's
    // speed=2 clip renders via setpts → 8 clips / 8 contributing layers.
    assert_eq!(li.layers, 8, "{li:?}");
    assert_eq!(li.clips, 8, "{li:?}");
    assert_eq!(li.skipped, 1, "layer-cap clip only: {li:?}");
    assert!(
        rep.warnings.iter().any(|w| w.contains("MAX_LAYERS")),
        "cap warning missing: {:?}", rep.warnings
    );
    assert!(
        !rep.warnings.iter().any(|w| w.contains("speed")),
        "speed must not warn anymore: {:?}", rep.warnings
    );
    assert!(tmp.path().join("caps.mp4").is_file());
}

/// E5 text clips + chapters end-to-end: a `kind:"text"` layer clip must burn
/// via the caption path, `markers[]` must reach the container chapters.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_text_clips_and_chapters() {
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj); // 64x48 @10fps, 2s

    // One big centered text clip (whole duration) + two chapters.
    std::fs::write(
        proj.join("layers.json"),
        r##"{"version":1,"markers":[
            {"id":"m1","atMs":500,"name":"Intro"},
            {"id":"m2","atMs":1500,"name":"Outro"}],
         "layers":[{"id":"L-txt","kind":"text","enabled":true,"clips":[
            {"id":"tc1","source":{"file":""},"srcInMs":0,"srcOutMs":2000,
             "timelineStartMs":0,
             "text":{"text":"HELLO","align":5,"x":32,"y":24}}]}]}"##,
    )
    .unwrap();

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    let rep = export_doc(tmp.path(), &proj, doc.clone(), "tc_on.mp4");
    assert!(rep.ok, "text-clip export failed: {:?}", rep.warnings);

    // Chapters: ffmetadata input + -map_chapters must appear in argv, and
    // ffprobe must report the chapter titles in the produced mp4.
    let cmd = rep.command.join(" ");
    assert!(cmd.contains("ffmetadata"), "no ffmetadata in argv: {cmd}");
    assert!(cmd.contains("-map_chapters"), "no map_chapters in argv: {cmd}");
    let fp = nexusvl_recorder::encoder::find_ffprobe().expect("ffprobe required");
    let probe = Command::new(fp)
        .args(["-v", "error", "-show_chapters", "-of", "json"])
        .arg(tmp.path().join("tc_on.mp4"))
        .output()
        .expect("spawn ffprobe");
    assert!(probe.status.success(), "ffprobe failed");
    let out = String::from_utf8_lossy(&probe.stdout);
    assert!(out.contains("Intro") && out.contains("Outro"), "chapters missing: {out}");

    // Pixels: HELLO burns bright glyphs over the testsrc background — the
    // text region must differ from a no-text export.
    let plain = {
        let mut d = doc.clone();
        d.tracks.layers.clear();
        d.tracks.markers.clear();
        export_doc(tmp.path(), &proj, d, "tc_plain.mp4")
    };
    assert!(plain.ok, "plain export failed: {:?}", plain.warnings);
    let on = frame_gray(&tmp.path().join("tc_on.mp4"), 1.0);
    let off = frame_gray(&tmp.path().join("tc_plain.mp4"), 1.0);
    assert!(diff_count(&on, &off) > 30, "text clip produced no pixels");
}

/// CODEX REVIEW3 MED regression: text clips must render even when the
/// captions track requests `render.mode: "none"` — they own a path
/// (GPU when compiled+available, else ASS burn). Asserted on pixels so
/// the test is backend-agnostic.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_text_clips_survive_captions_mode_none() {
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj);

    std::fs::write(
        proj.join("layers.json"),
        r##"{"version":1,"layers":[{"id":"L-txt","kind":"text","enabled":true,"clips":[
            {"id":"tc1","source":{"file":""},"srcInMs":0,"srcOutMs":2000,
             "timelineStartMs":0,
             "text":{"text":"HELLO","align":5,"x":32,"y":24}}]}]}"##,
    )
    .unwrap();

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    // Captions track explicitly silenced — text clips are their own track.
    doc.tracks.captions.enabled = true;
    doc.tracks.captions.render = Some(nexusvl_editor_engine::document::TrackRender {
        mode: nexusvl_editor_engine::document::RenderMode::None,
        fallback: None,
        ..Default::default()
    });

    let rep = export_doc(tmp.path(), &proj, doc.clone(), "tc_none_on.mp4");
    assert!(rep.ok, "export failed: {:?}", rep.warnings);

    let mut plain_doc = doc.clone();
    plain_doc.tracks.layers.clear();
    let plain = export_doc(tmp.path(), &proj, plain_doc, "tc_none_plain.mp4");
    assert!(plain.ok, "plain export failed: {:?}", plain.warnings);

    let on = frame_gray(&tmp.path().join("tc_none_on.mp4"), 1.0);
    let off = frame_gray(&tmp.path().join("tc_none_plain.mp4"), 1.0);
    assert!(
        diff_count(&on, &off) > 30,
        "text clip must render despite captions render.mode=none"
    );
}

// ---------------------------------------------------------------------------
// W-074-P4-B: a visual effect package really renders on export
// ---------------------------------------------------------------------------

/// Decode one frame to rgb24 rawvideo for colour assertions.
fn frame_rgb(video: &Path, at_secs: f64) -> Vec<u8> {
    let ff = ffmpeg().expect("ffmpeg required for e2e");
    let o = Command::new(ff)
        .args([
            "-hide_banner", "-v", "error", "-ss", &format!("{at_secs:.3}"), "-i",
        ])
        .arg(video)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .expect("spawn ffmpeg rgb frame extract");
    assert!(o.status.success(), "rgb frame extract failed");
    o.stdout
}

/// Mean chroma spread (max(R,G,B) - min(R,G,B)) of a rect in an rgb24 frame.
fn region_chroma(frame: &[u8], w: usize, x: usize, y: usize, rw: usize, rh: usize) -> f64 {
    let mut sum = 0u64;
    let mut n = 0u64;
    for yy in y..(y + rh).min(frame.len() / (w * 3)) {
        for xx in x..(x + rw).min(w) {
            let i = (yy * w + xx) * 3;
            let r = frame[i] as i32;
            let g = frame[i + 1] as i32;
            let b = frame[i + 2] as i32;
            sum += (r.max(g).max(b) - r.min(g).min(b)) as u64;
            n += 1;
        }
    }
    sum as f64 / n.max(1) as f64
}

/// W-074-P4-B: our own visual package (nexus.grayscale) rides the video
/// chain of a layer clip and really lands in the exported pixels.
#[test]
#[ignore = "requires ffmpeg/ffprobe binaries"]
fn e2e_visual_effect_package_renders_on_export() {
    // These tests are #[ignore]d — running them with --ignored is an explicit
    // request for real ffmpeg coverage, so a missing binary must fail loudly
    // instead of silently passing (CODEX E0-review N6).
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let ff = ffmpeg().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj); // 64x48 @10fps, 2s testsrc + 440Hz sine

    // A saturated red overlay, top-left quadrant, whole duration.
    let out = proj.join("red.mp4");
    let st = Command::new(&ff)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=red:size=16x12:rate=10:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&out)
        .status()
        .unwrap();
    assert!(st.success(), "red fixture failed");

    std::fs::write(
        proj.join("layers.json"),
        r##"{"version":1,"layers":[
            {"id":"L-red","kind":"video","enabled":true,"clips":[
                {"id":"cr","source":{"file":"red.mp4"},"srcInMs":0,"srcOutMs":2000,
                 "timelineStartMs":0,"transform":{"x":0,"y":0,"w":16,"h":12}}]}
        ]}"##,
    )
    .unwrap();

    let resolved = load_project(&proj).expect("load_project");
    let doc = build_render_document(&resolved);
    assert_eq!(doc.tracks.layers.len(), 1, "layers.json must flow into the doc");

    // Baseline: the same layer without the effect.
    let rep_plain = export_doc(tmp.path(), &proj, doc.clone(), "fx_plain.mp4");
    assert!(rep_plain.ok, "plain export failed: {:?}", rep_plain.warnings);

    // With nexus.grayscale applied to the clip.
    let mut doc_fx = doc;
    doc_fx.tracks.layers[0].clips[0].effects = vec![
        nexusvl_editor_engine::document::AppliedEffect {
            id: "nexus.grayscale".into(),
            params: std::collections::BTreeMap::new(),
            enabled: true,
        },
    ];
    let rep = export_doc(tmp.path(), &proj, doc_fx, "fx_gray.mp4");
    assert!(rep.ok, "effect export failed: {:?}", rep.warnings);

    // The compiled chain is in the ffmpeg command line.
    let cmd = rep.command.join(" ");
    assert!(
        cmd.contains("hue=s=0.000"),
        "the chain must ride the video chain: {cmd}"
    );

    // Pixels: the red overlay is saturated in the baseline and grey in the
    // effect export.
    let plain = frame_rgb(&tmp.path().join("fx_plain.mp4"), 0.5);
    let gray = frame_rgb(&tmp.path().join("fx_gray.mp4"), 0.5);
    let chroma_plain = region_chroma(&plain, 64, 0, 0, 16, 12);
    let chroma_gray = region_chroma(&gray, 64, 0, 0, 16, 12);
    assert!(
        chroma_plain > 40.0,
        "the red overlay must be saturated: {chroma_plain}"
    );
    assert!(
        chroma_gray < 12.0,
        "the grayscale effect must land in the pixels: {chroma_gray}"
    );
}

// ---------------------------------------------------------------------------
// CODEX-NVL-EXPORT-WGSL-PATH: a WGSL visual package bakes into export pixels
// ---------------------------------------------------------------------------

/// Mean gray value of a rect inside a WxH gray rawvideo frame (defined above
/// as `region_mean`; this comment anchors the vignette test to it).

/// CODEX-NVL-EXPORT-WGSL-PATH gate: a clip carrying `concat.vignette` (a WGSL
/// shader) is pre-rendered on the GPU and composited on export — the white
/// clip's corners darken while the centre stays bright, and the report counts
/// the package as rendered (not the old "export only" warning).
#[cfg(feature = "wgpu")]
#[test]
#[ignore = "requires ffmpeg/ffprobe + GPU adapter"]
fn e2e_wgsl_vignette_renders_on_export() {
    assert!(ffmpeg().is_some(), "ffmpeg/ffprobe required — install them or put them on PATH");
    let ff = ffmpeg().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_project(&proj); // 64x48 @10fps, 2s screen

    // A pure-white overlay covering the WHOLE canvas, so the vignette's
    // darkening shows cleanly at the corners.
    let white = proj.join("white.mp4");
    let st = Command::new(&ff)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "lavfi", "-i", "color=c=white:size=64x48:rate=10:duration=2",
            "-c:v", "libx264", "-pix_fmt", "yuv420p",
        ])
        .arg(&white)
        .status()
        .unwrap();
    assert!(st.success(), "white fixture failed");

    std::fs::write(
        proj.join("layers.json"),
        r##"{"version":1,"layers":[
            {"id":"L-white","kind":"video","enabled":true,"clips":[
                {"id":"cw","source":{"file":"white.mp4"},"srcInMs":0,"srcOutMs":2000,
                 "timelineStartMs":0,"transform":{"x":0,"y":0,"w":64,"h":48}}]}
        ]}"##,
    )
    .unwrap();

    let resolved = load_project(&proj).expect("load_project");
    let mut doc = build_render_document(&resolved);
    // Apply concat.vignette (WGSL) to the white clip; defaults → strength=50.
    doc.tracks.layers[0].clips[0].effects = vec![
        nexusvl_editor_engine::document::AppliedEffect {
            id: "concat.vignette".into(),
            params: std::collections::BTreeMap::new(),
            enabled: true,
        },
    ];

    let rep = export_doc(tmp.path(), &proj, doc, "vignette.mp4");
    assert!(rep.ok, "vignette export failed: {:?}", rep.warnings);
    // The package is counted as rendered, not warned "export only".
    let fx = rep.effects.expect("effects report");
    assert!(
        fx.packages.iter().any(|p| p.id == "concat.vignette" && p.rendered >= 1 && p.renders),
        "vignette must be rendered: {:?}", fx.packages
    );
    assert!(
        !rep.warnings.iter().any(|w| w.contains("concat.vignette") && w.contains("not in preview")),
        "vignette must not warn unrendered: {:?}", rep.warnings
    );

    // Pixels: the white clip's corner is darkened, its centre stays bright.
    let g = frame_gray(&tmp.path().join("vignette.mp4"), 1.0);
    let center = region_mean(&g, 64, 28, 20, 8, 8);
    let corner = region_mean(&g, 64, 0, 0, 8, 8);
    eprintln!("vignette export: center={center:.1} corner={corner:.1}");
    assert!(center > 200.0, "centre should stay bright: {center}");
    assert!(corner < 130.0, "corner should be darkened: {corner}");
    assert!(corner < center - 60.0, "corner much darker than centre: {corner} vs {center}");
}
