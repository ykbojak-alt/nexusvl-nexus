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
    let ff = ffmpeg().expect("ffmpeg required for e2e");
    let out = dir.join("screen.mp4");
    let vsrc = format!("testsrc=size=64x48:rate=10:duration={secs}");
    let asrc = format!("sine=frequency=440:duration={secs}");
    let st = Command::new(&ff)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "lavfi", "-i", vsrc.as_str(),
            "-f", "lavfi", "-i", asrc.as_str(),
            "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest",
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
            fps: 10,
            width: 64,
            height: 48,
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
    if ffmpeg().is_none() {
        eprintln!("skip: no ffmpeg");
        return;
    }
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
    if ffmpeg().is_none() {
        eprintln!("skip: no ffmpeg");
        return;
    }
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
    if ffmpeg().is_none() {
        eprintln!("skip: no ffmpeg");
        return;
    }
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
    if ffmpeg().is_none() {
        eprintln!("skip: no ffmpeg");
        return;
    }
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
