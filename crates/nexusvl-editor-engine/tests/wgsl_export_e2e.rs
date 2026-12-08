//! End-to-end gate for the WGSL export pre-render (FORGE 0.7.2 Variant 1):
//! a clip's source is baked through decode → GPU WGSL → qtrle `.mov`, then
//! decoded back and checked for the vignette's darkened corners — the same
//! expectation the preview golden asserts.
//!
//! Needs a GPU adapter and ffmpeg. Run manually:
//! `cargo test -p nexusvl-editor-engine --features wgpu --test wgsl_export_e2e -- --ignored --nocapture`

#![cfg(feature = "wgpu")]

use nexusvl_editor_engine::effects::EffectCatalogue;
use nexusvl_editor_engine::export::wgsl_bake::{bake, BakeSpec};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

fn ffmpeg() -> std::path::PathBuf {
    std::env::var_os("NEXUSVL_FFMPEG")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            let p = std::path::PathBuf::from(r"D:\tools\ffmpeg\ffmpeg.exe");
            p.is_file().then_some(p)
        })
        .expect("ffmpeg (NEXUSVL_FFMPEG or D:\\tools\\ffmpeg)")
}

fn luma(r: u8, g: u8, b: u8) -> f64 {
    0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64
}

/// Decode the whole `.mov` back to the first frame's RGBA at `w×h`.
fn first_frame(ffmpeg: &Path, mov: &Path, w: u32, h: u32) -> Vec<u8> {
    let out = Command::new(ffmpeg)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-i", &mov.to_string_lossy(),
            "-frames:v", "1",
            "-f", "rawvideo", "-pix_fmt", "rgba",
            "pipe:1",
        ])
        .output()
        .expect("ffmpeg decode");
    assert!(out.status.success(), "decode failed: {}", String::from_utf8_lossy(&out.stderr));
    let want = (w * h * 4) as usize;
    assert!(out.stdout.len() >= want, "short decode {} < {}", out.stdout.len(), want);
    out.stdout[..want].to_vec()
}

#[test]
#[ignore = "requires GPU adapter + ffmpeg"]
fn bake_vignette_darkens_corners() {
    let ffmpeg = ffmpeg();
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("white.mov");
    // 64x64 white, 10 fps, 1 s, lossless qtrle so the bake sees pure white.
    let st = Command::new(&ffmpeg)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "lavfi", "-i", "color=c=white:s=64x64:d=1:r=10",
            "-c:v", "qtrle", "-pix_fmt", "rgba",
            &src.to_string_lossy(),
        ])
        .status()
        .expect("gen white src");
    assert!(st.success(), "white source generation failed");

    let package = EffectCatalogue::builtin()
        .get("concat.vignette")
        .expect("concat.vignette ships")
        .clone();
    let params = BTreeMap::new(); // defaults: strength = 50
    let spec = BakeSpec {
        source: &src,
        src_in_ms: 0,
        out_span_ms: 1000,
        fps: 10,
        crop: None,
        out_size: (64, 64),
        flip_h: false,
        flip_v: false,
        effects: vec![(package, params)],
    };
    let mov = dir.path().join("baked.mov");
    bake(&ffmpeg, &spec, &mov, Duration::from_secs(120), None).expect("bake");
    assert!(mov.is_file() && std::fs::metadata(&mov).unwrap().len() > 0, "baked .mov empty");

    let w = 64u32;
    let h = 64u32;
    let rgba = first_frame(&ffmpeg, &mov, w, h);
    let px = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };
    let center = px(w / 2, h / 2);
    let corner = px(0, 0);
    let cl = luma(center[0], center[1], center[2]);
    let kl = luma(corner[0], corner[1], corner[2]);
    eprintln!("baked center={center:?} luma={cl:.2}  corner={corner:?} luma={kl:.2}");

    // Same expectation as the preview golden (±3 tolerance on the bounds).
    assert!(center[0] >= 245 && center[1] >= 245 && center[2] >= 245, "center near white: {center:?}");
    assert!(corner[0] <= 120 && corner[1] <= 120 && corner[2] <= 120, "corner darkened: {corner:?}");
    assert!(kl < cl - 80.0, "corner much darker than center: {kl:.2} vs {cl:.2}");
}
