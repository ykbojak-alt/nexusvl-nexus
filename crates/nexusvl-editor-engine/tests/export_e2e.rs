//! E1-T7 golden/integration: real ffmpeg end-to-end export.
//!
//! Ignored by default — requires `ffmpeg`/`ffprobe` on PATH (or the
//! recorder's bundled-tool lookup). Run with:
//! `cargo test -p nexusvl-editor-engine --features cli -- --ignored`

use nexusvl_editor_engine::contract::build_render_document;
use nexusvl_editor_engine::{export_headless, load_project, ExportRequest, ParityGrade, RendererBackend};
use nexusvl_recorder::project::{
    EditorState, Project, ProjectCapture, ProjectFiles, ProjectSource, Timeline, TimelineSegment,
};
use std::path::Path;
use std::process::Command;

fn ffmpeg() -> Option<std::path::PathBuf> {
    nexusvl_recorder::find_ffmpeg()
}

/// Build a minimal R4 project: 2s test-pattern screen.mp4 + manifest.
fn make_project(dir: &Path) {
    let ff = ffmpeg().expect("ffmpeg required for e2e");
    let out = dir.join("screen.mp4");
    let st = Command::new(&ff)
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
            duration_ms: 2_000,
            segments: vec![TimelineSegment {
                id: "s1".into(),
                start_ms: 0,
                end_ms: 2_000,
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
    assert!(rep.fallbacks.is_empty());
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
