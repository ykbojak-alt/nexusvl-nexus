//! WGSL export pre-render (track C batch 2, FORGE 0.7.2 Variant 1).
//!
//! A visual clip that carries WGSL effect packages is *baked*: the source
//! frames are decoded, its geometry (crop → fit/pad → flips) is applied by
//! ffmpeg, the WGSL chain runs on the GPU frame by frame via
//! [`crate::wgsl::runtime::WgslEffectRuntime`], and the result is written to
//! a lossless `qtrle` `.mov` cut to the clip's own span starting at output
//! `0`. `build_argv` then composites that `.mov` by `overlay` at the clip's
//! window — the pixels are the same ones the preview draws (same runtime,
//! same shader, same defaults), so preview and export agree.
//!
//! Only compiled under feature `wgpu`; without it export keeps the honest
//! "not rendered" warning.

#[cfg(feature = "wgpu")]
use crate::document::CropRect;
use crate::effects::EffectPackage;
use crate::error::{EngineError, Result};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// Everything [`bake`] needs to render one clip's effect-baked `.mov`.
pub struct BakeSpec<'a> {
    /// The clip's source media file (project-absolute).
    pub source: &'a Path,
    /// Source-relative start (ms) the clip shows from.
    pub src_in_ms: i64,
    /// Output span the clip occupies (ms): `vis_end - out_start`.
    pub out_span_ms: i64,
    /// Output frame rate.
    pub fps: u32,
    /// Pixel crop inside the source frame (before scale), if any.
    #[cfg(feature = "wgpu")]
    pub crop: Option<CropRect>,
    /// Placement size (px) the clip is drawn at — the baked frame size.
    pub out_size: (u32, u32),
    /// Horizontal/vertical mirror the clip applies.
    pub flip_h: bool,
    pub flip_v: bool,
    /// The visual WGSL packages applied to this clip, in application
    /// order, with their resolved parameter values.
    pub effects: Vec<(EffectPackage, BTreeMap<String, f64>)>,
}

/// Bake the clip's effect chain into `out` (`.mov`, qtrle/rgba). Returns the
/// number of frames written.
pub fn bake(
    ffmpeg: &Path,
    spec: &BakeSpec<'_>,
    out: &Path,
    timeout: Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<()> {
    #[cfg(feature = "wgpu")]
    {
        bake_gpu(ffmpeg, spec, out, timeout, cancel)
    }
    #[cfg(not(feature = "wgpu"))]
    {
        let _ = (ffmpeg, spec, out, timeout, cancel);
        Err(EngineError::Unsupported(
            "WGSL effect pre-render requires feature `wgpu` (not compiled)".into(),
        ))
    }
}

#[cfg(feature = "wgpu")]
fn bake_gpu(
    ffmpeg: &Path,
    spec: &BakeSpec<'_>,
    out: &Path,
    timeout: Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<()> {
    use crate::wgsl::runtime::{WgslEffectRuntime, WgslFrameInput};
    use std::io::{Read, Write};

    let (tw, th) = (spec.out_size.0.max(1), spec.out_size.1.max(1));
    let fps = spec.fps.max(1);
    let span_s = (spec.out_span_ms.max(1) as f64) / 1000.0;
    let frames = ((spec.out_span_ms as f64 * fps as f64) / 1000.0).ceil().max(1.0) as usize;
    let frame_bytes = tw as usize * th as usize * 4;

    // Compile the WGSL chain once.
    let runtime = WgslEffectRuntime::new()?;
    let mut passes = Vec::with_capacity(spec.effects.len());
    for (pkg, params) in &spec.effects {
        let pass = runtime.compile_package(pkg)?;
        passes.push((pass, params.clone()));
    }

    // Geometry vf — mirrors build_argv's per-clip chain minus the effect
    // fragment (which runs on the GPU here).
    let mut vf: Vec<String> = Vec::new();
    if let Some(c) = spec.crop {
        if c.w > 0 && c.h > 0 {
            vf.push(format!("crop={}:{}:{}:{}", c.w, c.h, c.x.max(0), c.y.max(0)));
        }
    }
    vf.push(format!(
        "scale={tw}:{th}:force_original_aspect_ratio=decrease"
    ));
    vf.push(format!("pad={tw}:{th}:(ow-iw)/2:(oh-ih)/2"));
    vf.push("setsar=1".into());
    if spec.flip_h {
        vf.push("hflip".into());
    }
    if spec.flip_v {
        vf.push("vflip".into());
    }
    let vf = vf.join(",");

    // Decoder: source → geometry → rawvideo RGBA at tw×th on stdout.
    let mut dec_cmd = std::process::Command::new(ffmpeg);
    crate::no_window(&mut dec_cmd);
    dec_cmd.args([
        "-hide_banner", "-loglevel", "error", "-y",
        "-ss",
        &format!("{:.3}", spec.src_in_ms.max(0) as f64 / 1000.0),
        "-i",
        &spec.source.to_string_lossy(),
        "-t",
        &format!("{span_s:.3}"),
        "-an",
        "-vf",
        &vf,
        "-r",
        &fps.to_string(),
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "pipe:1",
    ]);
    let mut dec = dec_cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|e| EngineError::Export(format!("wgsl bake decoder spawn: {e}")))?;

    // Writer: rawvideo RGBA → qtrle `.mov`.
    let mut enc_cmd = std::process::Command::new(ffmpeg);
    crate::no_window(&mut enc_cmd);
    enc_cmd.args([
        "-hide_banner", "-loglevel", "error", "-y",
        "-f", "rawvideo",
        "-pix_fmt", "rgba",
        "-s", &format!("{tw}x{th}"),
        "-r", &fps.to_string(),
        "-i", "pipe:0",
        "-an",
        "-c:v", "qtrle",
        "-pix_fmt", "rgba",
        &out.to_string_lossy(),
    ]);
    let mut enc = enc_cmd
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .map_err(|e| EngineError::Export(format!("wgsl bake encoder spawn: {e}")))?;

    let mut dec_out = dec.stdout.take().expect("decoder stdout piped");
    let mut enc_in = enc.stdin.take().expect("encoder stdin piped");
    let deadline = std::time::Instant::now() + timeout;

    let mut buf = vec![0u8; frame_bytes];
    let mut written = 0usize;
    let run: Result<()> = (|| {
        for i in 0..frames {
            if let Some(c) = cancel {
                if c.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(EngineError::Cancelled);
                }
            }
            if std::time::Instant::now() > deadline {
                return Err(EngineError::Export(format!(
                    "wgsl bake timed out after {}s",
                    timeout.as_secs()
                )));
            }
            // Read one full frame; a short read means the source ran out —
            // stop early (the tail holds on the last written frame).
            let mut filled = 0usize;
            while filled < frame_bytes {
                match dec_out.read(&mut buf[filled..]) {
                    Ok(0) => break,
                    Ok(n) => filled += n,
                    Err(e) => return Err(EngineError::Export(format!("wgsl bake read: {e}"))),
                }
            }
            if filled < frame_bytes {
                break;
            }
            let out_ms = (i as f64 * 1000.0 / fps as f64) as i64;
            let time = out_ms as f32 / 1000.0;
            let mut rgba = buf.clone();
            for (pass, params) in &passes {
                let empty = BTreeMap::new();
                rgba = runtime.render_rgba(
                    pass,
                    WgslFrameInput {
                        rgba: &rgba,
                        width: tw,
                        height: th,
                        time,
                        intensity: 1.0,
                        clip_time: time,
                        values: params,
                        defaults: &empty,
                    },
                )?;
            }
            enc_in
                .write_all(&rgba)
                .map_err(|e| EngineError::Export(format!("wgsl bake write: {e}")))?;
            written += 1;
        }
        Ok(())
    })();

    // Close pipes and reap both processes.
    drop(enc_in);
    drop(dec_out);
    let enc_status = enc.wait().map_err(|e| EngineError::Export(format!("wgsl bake enc wait: {e}")))?;
    let _ = dec.kill();
    let mut dec_err = String::new();
    if let Some(mut e) = dec.stderr.take() {
        let _ = e.read_to_string(&mut dec_err);
    }
    let _ = dec.wait();

    // A cancelled/timed-out loop surfaces that error; otherwise a non-zero
    // encoder status (or zero frames) is the real failure.
    run?;
    if !enc_status.success() {
        let mut e = String::new();
        if let Some(mut s) = enc.stderr.take() {
            let _ = s.read_to_string(&mut e);
        }
        return Err(EngineError::Export(format!(
            "wgsl bake encoder exited {enc_status}: {}",
            e.trim()
        )));
    }
    if written == 0 {
        let tail: String = dec_err.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
        return Err(EngineError::Export(format!(
            "wgsl bake wrote no frames: {}",
            if tail.is_empty() { dec_err.trim().to_string() } else { tail }
        )));
    }
    Ok(())
}
