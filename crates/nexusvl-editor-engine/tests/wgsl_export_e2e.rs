//! End-to-end gate for the WGSL export pre-render (FORGE 0.7.2 Variant 1):
//! a clip's source is baked through decode -> GPU WGSL -> qtrle `.mov`, then
//! decoded back and checked against the SAME expected values the preview
//! golden (`tests/wgsl_gpu.rs`) asserts — this is the preview<->export parity
//! gate. Same runtime, same shader, same defaults, so the baked pixels must
//! match the preview pixels within +/-3 (8-bit rounding over the extra
//! qtrle/ffmpeg decode round-trip).
//!
//! Needs a GPU adapter and ffmpeg. Run manually:
//! `cargo test -p nexusvl-editor-engine --features wgpu --test wgsl_export_e2e -- --ignored --nocapture`

#![cfg(feature = "wgpu")]

use nexusvl_editor_engine::effects::{EffectCatalogue, EffectPackage};
use nexusvl_editor_engine::export::wgsl_bake::{bake, BakeSpec};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

fn ffmpeg() -> PathBuf {
    std::env::var_os("NEXUSVL_FFMPEG")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            let p = PathBuf::from(r"D:\tools\ffmpeg\ffmpeg.exe");
            p.is_file().then_some(p)
        })
        .expect("ffmpeg (NEXUSVL_FFMPEG or D:\\tools\\ffmpeg)")
}

fn luma(r: u8, g: u8, b: u8) -> f64 {
    0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64
}

fn defaults_of(package: &EffectPackage) -> BTreeMap<String, f64> {
    package.params.iter().map(|p| (p.key.clone(), p.default)).collect()
}

/// Write a lossless qtrle `.mov` of `frames` solid RGBA `colour` frames at
/// `w×h`, `fps`. Feeding raw RGBA straight through qtrle avoids the yuv->rgb
/// round-trip that shifts colour sources by ~2 (255 -> 253), so the bake sees
/// exactly the preview's input pixels.
fn solid_source(ffmpeg: &Path, dir: &Path, name: &str, w: u32, h: u32, colour: [u8; 4], fps: u32, frames: u32) -> PathBuf {
    let out = dir.join(format!("{name}.mov"));
    let mut enc = Command::new(ffmpeg)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "rawvideo", "-pix_fmt", "rgba",
            "-s", &format!("{w}x{h}"), "-r", &fps.to_string(),
            "-i", "pipe:0",
            "-c:v", "qtrle", "-pix_fmt", "rgba",
            &out.to_string_lossy(),
        ])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn source encoder");
    {
        let mut stdin = enc.stdin.take().unwrap();
        let frame = colour.repeat((w * h) as usize);
        for _ in 0..frames {
            stdin.write_all(&frame).unwrap();
        }
    }
    let st = enc.wait().expect("source encoder wait");
    assert!(st.success(), "source generation failed for {name}");
    out
}

/// Decode every frame of the `.mov` back to raw RGBA; returns (w*h*4)-sized frames.
fn all_frames(ffmpeg: &Path, mov: &Path, w: u32, h: u32) -> Vec<Vec<u8>> {
    let out = Command::new(ffmpeg)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-i", &mov.to_string_lossy(),
            "-f", "rawvideo", "-pix_fmt", "rgba",
            "pipe:1",
        ])
        .output()
        .expect("ffmpeg decode");
    assert!(out.status.success(), "decode failed: {}", String::from_utf8_lossy(&out.stderr));
    let fs = (w * h * 4) as usize;
    assert!(out.stdout.len() >= fs, "short decode {} < {}", out.stdout.len(), fs);
    out.stdout.chunks_exact(fs).map(|c| c.to_vec()).collect()
}

/// The centre pixel of frame at `ms` (index = round(ms/1000*fps)).
fn centre_at(frames: &[Vec<u8>], w: u32, h: u32, fps: u32, ms: f64) -> [u8; 4] {
    let idx = ((ms / 1000.0 * fps as f64).round() as usize).min(frames.len() - 1);
    let f = &frames[idx];
    let x = w / 2;
    let y = h / 2;
    let i = ((y * w + x) * 4) as usize;
    [f[i], f[i + 1], f[i + 2], f[i + 3]]
}

fn near(a: u8, want: i32, tol: i32) -> bool {
    (a as i32 - want).abs() <= tol
}

const TOL: i32 = 3;

fn assert_rgb(label: &str, px: [u8; 4], want: [i32; 3]) {
    assert!(
        near(px[0], want[0], TOL) && near(px[1], want[1], TOL) && near(px[2], want[2], TOL),
        "{label}: baked RGB [{},{},{}] != preview ~[{},{},{}] within ±{TOL}",
        px[0], px[1], px[2], want[0], want[1], want[2]
    );
}

/// Bake one package over a solid source, decode, return all frames.
fn bake_pkg(
    ffmpeg: &Path,
    dir: &Path,
    ff: u32,
    pkg_id: &str,
    src: &Path,
    values: BTreeMap<String, f64>,
) -> Vec<Vec<u8>> {
    let package = EffectCatalogue::builtin().get(pkg_id).expect(pkg_id).clone();
    let spec = BakeSpec {
        source: src,
        src_in_ms: 0,
        out_span_ms: 1000,
        fps: ff,
        crop: None,
        out_size: (16, 16),
        flip_h: false,
        flip_v: false,
        effects: vec![(package, values)],
    };
    let mov = dir.join(format!("baked-{pkg_id}.mov"));
    bake(ffmpeg, &spec, &mov, Duration::from_secs(120), None).expect("bake");
    assert!(mov.is_file() && std::fs::metadata(&mov).unwrap().len() > 0, "baked .mov empty: {pkg_id}");
    all_frames(ffmpeg, &mov, 16, 16)
}

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

// ---------------------------------------------------------------------------
// vignette (CODEX's original gate) — full-frame white on 64x64, corners dark.
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter + ffmpeg"]
fn bake_vignette_darkens_corners() {
    let ffmpeg = ffmpeg();
    let dir = tmp();
    let src = dir.path().join("white.mov");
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

    let package = EffectCatalogue::builtin().get("concat.vignette").expect("concat.vignette ships").clone();
    let spec = BakeSpec {
        source: &src,
        src_in_ms: 0,
        out_span_ms: 1000,
        fps: 10,
        crop: None,
        out_size: (64, 64),
        flip_h: false,
        flip_v: false,
        effects: vec![(package, BTreeMap::new())],
    };
    let mov = dir.path().join("baked.mov");
    bake(&ffmpeg, &spec, &mov, Duration::from_secs(120), None).expect("bake");
    let frames = all_frames(&ffmpeg, &mov, 64, 64);
    let f = &frames[0];
    let w = 64u32;
    let h = 64u32;
    let px = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [f[i], f[i + 1], f[i + 2], f[i + 3]]
    };
    let center = px(w / 2, h / 2);
    let corner = px(0, 0);
    let cl = luma(center[0], center[1], center[2]);
    let kl = luma(corner[0], corner[1], corner[2]);
    eprintln!("vignette baked center={center:?} luma={cl:.2}  corner={corner:?} luma={kl:.2}");
    assert!(center[0] >= 245 && center[1] >= 245 && center[2] >= 245, "center near white: {center:?}");
    assert!(corner[0] <= 120 && corner[1] <= 120 && corner[2] <= 120, "corner darkened: {corner:?}");
    assert!(kl < cl - 80.0, "corner much darker than center: {kl:.2} vs {cl:.2}");
}

// ---------------------------------------------------------------------------
// adjust: identity 128; exposure -1 white -> 127, grey128 -> 64 (preview golden).
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter + ffmpeg"]
fn bake_adjust_matches_preview() {
    let ffmpeg = ffmpeg();
    let dir = tmp();
    let (w, h, fps) = (16u32, 16u32, 10u32);
    let defaults = defaults_of(&EffectCatalogue::builtin().get("concat.adjust").unwrap());

    let grey = solid_source(&ffmpeg, dir.path(), "grey", w, h, [128, 128, 128, 255], fps, 10);
    let mut v = BTreeMap::new();
    v.insert("exposure".to_string(), -1.0);

    // identity (defaults) grey -> 128
    let mut dflt = BTreeMap::new();
    dflt.insert("exposure".to_string(), defaults["exposure"]);
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.adjust", &grey, dflt);
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake adjust identity grey -> {p:?}");
    assert_rgb("adjust identity", p, [128, 128, 128]);

    // exposure -1 grey -> 64
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.adjust", &grey, v.clone());
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake adjust exp-1 grey -> {p:?}");
    assert_rgb("adjust exp-1 grey", p, [64, 64, 64]);

    // exposure -1 white -> 127
    let white = solid_source(&ffmpeg, dir.path(), "white", w, h, [255, 255, 255, 255], fps, 10);
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.adjust", &white, v);
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake adjust exp-1 white -> {p:?}");
    assert_rgb("adjust exp-1 white", p, [127, 127, 127]);
}

// ---------------------------------------------------------------------------
// posterize: levels=4 white -> 255, grey128 -> 96.
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter + ffmpeg"]
fn bake_posterize_matches_preview() {
    let ffmpeg = ffmpeg();
    let dir = tmp();
    let (w, h, fps) = (16u32, 16u32, 10u32);
    let d = defaults_of(&EffectCatalogue::builtin().get("concat.posterize").unwrap());
    let mut dflt = BTreeMap::new();
    dflt.insert("levels".to_string(), d["levels"]);

    let white = solid_source(&ffmpeg, dir.path(), "white", w, h, [255, 255, 255, 255], fps, 10);
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.posterize", &white, dflt.clone());
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake posterize white -> {p:?}");
    assert_rgb("posterize white", p, [255, 255, 255]);

    let grey = solid_source(&ffmpeg, dir.path(), "grey", w, h, [128, 128, 128, 255], fps, 10);
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.posterize", &grey, dflt);
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake posterize grey128 -> {p:?}");
    assert_rgb("posterize grey128", p, [96, 96, 96]);
}

// ---------------------------------------------------------------------------
// remove-black: alpha by luminance — black -> 0, white -> 255, grey128 -> 124.
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter + ffmpeg"]
fn bake_remove_black_matches_preview() {
    let ffmpeg = ffmpeg();
    let dir = tmp();
    let (w, h, fps) = (16u32, 16u32, 10u32);
    let d = defaults_of(&EffectCatalogue::builtin().get("concat.remove-black").unwrap());
    let mut dflt = BTreeMap::new();
    dflt.insert("threshold".to_string(), d["threshold"]);
    dflt.insert("strength".to_string(), d["strength"]);

    let black = solid_source(&ffmpeg, dir.path(), "black", w, h, [0, 0, 0, 255], fps, 10);
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.remove-black", &black, dflt.clone());
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake remove-black black -> {p:?}");
    assert!(near(p[3], 0, TOL), "black alpha {} want ~0", p[3]);

    let white = solid_source(&ffmpeg, dir.path(), "white", w, h, [255, 255, 255, 255], fps, 10);
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.remove-black", &white, dflt.clone());
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake remove-black white -> {p:?}");
    assert!(near(p[3], 255, TOL), "white alpha {} want ~255", p[3]);

    let grey = solid_source(&ffmpeg, dir.path(), "grey", w, h, [128, 128, 128, 255], fps, 10);
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.remove-black", &grey, dflt);
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake remove-black grey128 -> {p:?}");
    assert!(near(p[3], 124, TOL), "grey128 alpha {} want ~124", p[3]);
}

// ---------------------------------------------------------------------------
// white-balance: identity 128; 2000K [255,85,2]; 11000K [103,129,186].
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter + ffmpeg"]
fn bake_white_balance_matches_preview() {
    let ffmpeg = ffmpeg();
    let dir = tmp();
    let (w, h, fps) = (16u32, 16u32, 10u32);
    let d = defaults_of(&EffectCatalogue::builtin().get("concat.white-balance").unwrap());
    let mut dflt = BTreeMap::new();
    dflt.insert("temperature".to_string(), d["temperature"]);
    dflt.insert("tint".to_string(), d["tint"]);

    let grey = solid_source(&ffmpeg, dir.path(), "grey", w, h, [128, 128, 128, 255], fps, 10);

    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.white-balance", &grey, dflt.clone());
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake white-balance identity -> {p:?}");
    assert_rgb("white-balance identity", p, [128, 128, 128]);

    let mut warm = dflt.clone();
    warm.insert("temperature".to_string(), 2000.0);
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.white-balance", &grey, warm);
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake white-balance 2000K -> {p:?}");
    assert_rgb("white-balance 2000K", p, [255, 85, 2]);

    let mut cold = dflt;
    cold.insert("temperature".to_string(), 11000.0);
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.white-balance", &grey, cold);
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake white-balance 11000K -> {p:?}");
    assert_rgb("white-balance 11000K", p, [103, 129, 186]);
}

// ---------------------------------------------------------------------------
// flicker: amount 0 identity; default t=0.1 -> 105, t=0.6 -> 125.
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter + ffmpeg"]
fn bake_flicker_matches_preview() {
    let ffmpeg = ffmpeg();
    let dir = tmp();
    let (w, h, fps) = (16u32, 16u32, 10u32);
    let d = defaults_of(&EffectCatalogue::builtin().get("concat.flicker").unwrap());
    let mut dflt = BTreeMap::new();
    dflt.insert("amount".to_string(), d["amount"]);
    dflt.insert("speed".to_string(), d["speed"]);

    let grey = solid_source(&ffmpeg, dir.path(), "grey", w, h, [128, 128, 128, 255], fps, 10);

    // amount 0 -> identity
    let mut off = dflt.clone();
    off.insert("amount".to_string(), 0.0);
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.flicker", &grey, off);
    let p = centre_at(&fr, w, h, fps, 0.0);
    eprintln!("bake flicker amount0 -> {p:?}");
    assert_rgb("flicker amount0", p, [128, 128, 128]);

    // default amount, t=0.1 -> 105
    let fr = bake_pkg(&ffmpeg, dir.path(), fps, "concat.flicker", &grey, dflt.clone());
    let p = centre_at(&fr, w, h, fps, 100.0);
    eprintln!("bake flicker t=0.1 -> {p:?}");
    assert_rgb("flicker t=0.1", p, [105, 105, 105]);

    // default amount, t=0.6 -> 125
    let p = centre_at(&fr, w, h, fps, 600.0);
    eprintln!("bake flicker t=0.6 -> {p:?}");
    assert_rgb("flicker t=0.6", p, [125, 125, 125]);
}
