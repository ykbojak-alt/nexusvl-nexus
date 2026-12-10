//! GPU golden tests for the WGSL effect runtime (batch 2).
//!
//! Requires a real GPU adapter. Run manually:
//! `cargo test -p nexusvl-editor-engine --features wgpu --test wgsl_gpu -- --ignored --nocapture`
//!
//! Vignette (position-dependent) is checked at 64x64; the other five packages are
//! uniform spatial transforms, so a small 16x16 frame with a solid colour is enough.
//! Readback is linear-light (proven by the vignette golden: white 255 -> corner 17);
//! the expected numbers below are FORGE's linear-light values from
//! `FORGE-nexusvl-0.7.2-qa-run.md`. Tolerances are +/-3 (8-bit rounding + float
//! differences across adapters) which still keeps every assertion meaningful.
//!
//! These goldens are the preview side of the preview<->export parity gate: when the
//! export path (decode -> WGSL -> encode) lands, the same frames are rendered on the
//! export side and compared to these +/-3.

#![cfg(feature = "wgpu")]

use nexusvl_editor_engine::effects::{EffectCatalogue, EffectPackage};
use nexusvl_editor_engine::wgsl::runtime::{CompiledWgslPass, WgslEffectRuntime, WgslFrameInput};
use std::collections::BTreeMap;

fn luma(r: u8, g: u8, b: u8) -> f64 {
    0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64
}

/// Package-declared defaults (key -> default from `effect.toml`).
fn defaults_of(package: &EffectPackage) -> BTreeMap<String, f64> {
    package.params.iter().map(|p| (p.key.clone(), p.default)).collect()
}

/// A w*h frame filled with one RGBA colour.
fn solid(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    let mut v = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        v.extend_from_slice(&c);
    }
    v
}

/// Render one package over a solid frame and return the readback.
#[allow(clippy::too_many_arguments)]
fn render(
    rt: &WgslEffectRuntime,
    pass: &CompiledWgslPass,
    w: u32,
    h: u32,
    rgba: &[u8],
    values: &BTreeMap<String, f64>,
    defaults: &BTreeMap<String, f64>,
    clip_time: f32,
) -> Vec<u8> {
    rt.render_rgba(
        pass,
        WgslFrameInput {
            rgba,
            width: w,
            height: h,
            time: clip_time,
            intensity: 1.0,
            clip_time,
            values,
            defaults,
        },
    )
    .expect("render package")
}

fn px(out: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [out[i], out[i + 1], out[i + 2], out[i + 3]]
}

fn near(actual: u8, expected: i32, tol: i32) -> bool {
    (actual as i32 - expected).abs() <= tol
}

const TOL: i32 = 3;

fn assert_rgb(label: &str, px: [u8; 4], want: [i32; 3], tol: i32) {
    assert!(
        near(px[0], want[0], tol) && near(px[1], want[1], tol) && near(px[2], want[2], tol),
        "{label}: got RGB [{},{},{}], want ~[{},{},{}] (±{tol})",
        px[0], px[1], px[2], want[0], want[1], want[2]
    );
}

// ---------------------------------------------------------------------------
// vignette (position-dependent) — 64x64 white -> center white, corner dark.
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter"]
fn gpu_vignette_white64_darkens_corners() {
    let package = EffectCatalogue::builtin()
        .get("concat.vignette")
        .expect("concat.vignette package ships")
        .clone();

    let runtime = WgslEffectRuntime::new().expect("wgpu runtime");
    let pass = runtime.compile_package(&package).expect("compile vignette");

    let w = 64u32;
    let h = 64u32;
    let rgba = solid(w, h, [255, 255, 255, 255]);
    let values = BTreeMap::new();
    let defaults = defaults_of(&package);

    let out = render(&runtime, &pass, w, h, &rgba, &values, &defaults, 0.0);

    assert_eq!(out.len(), rgba.len());
    let center = px(&out, w, w / 2, h / 2);
    let corner = px(&out, w, 0, 0);
    let center_luma = luma(center[0], center[1], center[2]);
    let corner_luma = luma(corner[0], corner[1], corner[2]);

    eprintln!("vignette center RGBA={center:?} luma={center_luma:.2}");
    eprintln!("vignette corner RGBA={corner:?} luma={corner_luma:.2}");
    eprintln!("vignette delta={:.2}", center_luma - corner_luma);

    assert!(center[0] >= 245 && center[1] >= 245 && center[2] >= 245, "center should stay near white: {center:?}");
    assert_eq!(center[3], 255, "center alpha");
    assert!(corner[0] <= 120 && corner[1] <= 120 && corner[2] <= 120, "corner should be darkened: {corner:?}");
    assert_eq!(corner[3], 255, "corner alpha");
    assert!(corner_luma < center_luma - 80.0, "corner must be much darker than center: corner={corner_luma} center={center_luma}");
}

// ---------------------------------------------------------------------------
// adjust: identity at defaults; exposure -1 halves the light (white->127, grey128->64).
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter"]
fn gpu_adjust_identity_and_exposure_minus1() {
    let package = EffectCatalogue::builtin().get("concat.adjust").expect("concat.adjust ships").clone();
    let runtime = WgslEffectRuntime::new().expect("wgpu runtime");
    let pass = runtime.compile_package(&package).expect("compile adjust");
    let defaults = defaults_of(&package);
    let (w, h) = (16u32, 16u32);

    // identity (defaults): grey128 stays grey128
    let grey = solid(w, h, [128, 128, 128, 255]);
    let out = render(&runtime, &pass, w, h, &grey, &BTreeMap::new(), &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("adjust identity grey128 -> {p:?}");
    assert_rgb("adjust identity", p, [128, 128, 128], TOL);

    // exposure -1, white -> ~127 (halve light in linear)
    let white = solid(w, h, [255, 255, 255, 255]);
    let mut v = BTreeMap::new();
    v.insert("exposure".to_string(), -1.0);
    let out = render(&runtime, &pass, w, h, &white, &v, &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("adjust exp-1 white -> {p:?}");
    assert_rgb("adjust exp-1 white", p, [127, 127, 127], TOL);

    // exposure -1, grey128 -> ~64
    let out = render(&runtime, &pass, w, h, &grey, &v, &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("adjust exp-1 grey128 -> {p:?}");
    assert_rgb("adjust exp-1 grey128", p, [64, 64, 64], TOL);
}

// ---------------------------------------------------------------------------
// posterize: levels=4 -> white stays 255, grey128 -> 96 (linear).
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter"]
fn gpu_posterize_levels4() {
    let package = EffectCatalogue::builtin().get("concat.posterize").expect("concat.posterize ships").clone();
    let runtime = WgslEffectRuntime::new().expect("wgpu runtime");
    let pass = runtime.compile_package(&package).expect("compile posterize");
    let defaults = defaults_of(&package); // levels = 4
    let (w, h) = (16u32, 16u32);

    let white = solid(w, h, [255, 255, 255, 255]);
    let out = render(&runtime, &pass, w, h, &white, &BTreeMap::new(), &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("posterize lev4 white -> {p:?}");
    assert_rgb("posterize white", p, [255, 255, 255], TOL);

    let grey = solid(w, h, [128, 128, 128, 255]);
    let out = render(&runtime, &pass, w, h, &grey, &BTreeMap::new(), &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("posterize lev4 grey128 -> {p:?}");
    assert_rgb("posterize grey128", p, [96, 96, 96], TOL);
}

// ---------------------------------------------------------------------------
// remove-black: alpha = clamp(light * strength/100, 0, 1) over threshold.
// black -> alpha 0, white -> alpha 255, grey128 -> alpha 124.
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter"]
fn gpu_remove_black_alpha_by_luminance() {
    let package = EffectCatalogue::builtin().get("concat.remove-black").expect("concat.remove-black ships").clone();
    let runtime = WgslEffectRuntime::new().expect("wgpu runtime");
    let pass = runtime.compile_package(&package).expect("compile remove-black");
    let defaults = defaults_of(&package); // threshold = 4, strength = 100
    let (w, h) = (16u32, 16u32);
    let empty = BTreeMap::new();

    let black = solid(w, h, [0, 0, 0, 255]);
    let out = render(&runtime, &pass, w, h, &black, &empty, &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("remove-black black -> {p:?}");
    assert!(near(p[3], 0, TOL), "black should be transparent: alpha {} want ~0", p[3]);

    let white = solid(w, h, [255, 255, 255, 255]);
    let out = render(&runtime, &pass, w, h, &white, &empty, &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("remove-black white -> {p:?}");
    assert!(near(p[3], 255, TOL), "white should stay opaque: alpha {} want ~255", p[3]);

    let grey = solid(w, h, [128, 128, 128, 255]);
    let out = render(&runtime, &pass, w, h, &grey, &empty, &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("remove-black grey128 -> {p:?}");
    assert!(near(p[3], 124, TOL), "grey128 alpha {} want ~124", p[3]);
}

// ---------------------------------------------------------------------------
// white-balance: identity at 6500K; temp 2000 warm [255,85,2]; temp 11000 cold [103,129,186].
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter"]
fn gpu_white_balance_temperature() {
    let package = EffectCatalogue::builtin().get("concat.white-balance").expect("concat.white-balance ships").clone();
    let runtime = WgslEffectRuntime::new().expect("wgpu runtime");
    let pass = runtime.compile_package(&package).expect("compile white-balance");
    let defaults = defaults_of(&package); // temperature = 6500, tint = 0
    let (w, h) = (16u32, 16u32);
    let grey = solid(w, h, [128, 128, 128, 255]);

    // identity at 6500K
    let out = render(&runtime, &pass, w, h, &grey, &BTreeMap::new(), &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("white-balance identity grey128 -> {p:?}");
    assert_rgb("white-balance identity", p, [128, 128, 128], TOL);

    // temp 2000 (warm): R much greater than B
    let mut v = BTreeMap::new();
    v.insert("temperature".to_string(), 2000.0);
    let out = render(&runtime, &pass, w, h, &grey, &v, &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("white-balance temp2000 grey128 -> {p:?}");
    assert_rgb("white-balance temp2000", p, [255, 85, 2], TOL);

    // temp 11000 (cold): B greater than R
    let mut v = BTreeMap::new();
    v.insert("temperature".to_string(), 11000.0);
    let out = render(&runtime, &pass, w, h, &grey, &v, &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("white-balance temp11000 grey128 -> {p:?}");
    assert_rgb("white-balance temp11000", p, [103, 129, 186], TOL);
}

// ---------------------------------------------------------------------------
// flicker: amount 0 -> identity; default amount over clip_time changes brightness.
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter"]
fn gpu_flicker_amount_and_time() {
    let package = EffectCatalogue::builtin().get("concat.flicker").expect("concat.flicker ships").clone();
    let runtime = WgslEffectRuntime::new().expect("wgpu runtime");
    let pass = runtime.compile_package(&package).expect("compile flicker");
    let defaults = defaults_of(&package); // amount = 55, speed = 12
    let (w, h) = (16u32, 16u32);
    let grey = solid(w, h, [128, 128, 128, 255]);

    // amount 0 -> no flicker, identity
    let mut v = BTreeMap::new();
    v.insert("amount".to_string(), 0.0);
    let out = render(&runtime, &pass, w, h, &grey, &v, &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("flicker amount0 -> {p:?}");
    assert_rgb("flicker amount0", p, [128, 128, 128], TOL);

    // default amount, clip_time 0.1 -> ~105
    let out = render(&runtime, &pass, w, h, &grey, &BTreeMap::new(), &defaults, 0.1);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("flicker default t=0.1 -> {p:?}");
    assert_rgb("flicker t=0.1", p, [105, 105, 105], TOL);

    // default amount, clip_time 0.6 -> ~125
    let out = render(&runtime, &pass, w, h, &grey, &BTreeMap::new(), &defaults, 0.6);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("flicker default t=0.6 -> {p:?}");
    assert_rgb("flicker t=0.6", p, [125, 125, 125], TOL);

    // and the frames differ (flicker actually moves with time)
    assert!(px(&render(&runtime, &pass, w, h, &grey, &BTreeMap::new(), &defaults, 0.1), w, w / 2, h / 2)[0]
        != px(&render(&runtime, &pass, w, h, &grey, &BTreeMap::new(), &defaults, 0.6), w, w / 2, h / 2)[0]);
}

// ---------------------------------------------------------------------------
// LUT identity (0.7.3): the group-2 table is a real 32^3 identity, so an effect
// that grades through `lut()` returns its input unchanged. A synthetic package
// whose whole body is `lut(sample(uv).rgb)` exercises the host's `lut()` path
// (no shipped effect calls it yet) over the runtime's actual 32^3 Rgba8 table.
// grey128 -> ~128 proves the identity table does not shift colour.
// ---------------------------------------------------------------------------
#[test]
#[ignore = "requires GPU adapter"]
fn gpu_lut_identity_passthrough() {
    use nexusvl_editor_engine::effects::{EffectPackage, PackageKind, WgslSpec, WgslSpace};

    let mut package = EffectPackage {
        format: 2,
        id: "test.lut-passthrough".into(),
        name: "LUT passthrough".into(),
        kind: PackageKind::Effect,
        category: "Test".into(),
        order: 0,
        intensity: None,
        description: String::new(),
        aliases: Vec::new(),
        params: Vec::new(),
        ffmpeg: None,
        wgsl: None,
    };
    package.wgsl = Some(WgslSpec {
        entry: "effect.wgsl".into(),
        space: WgslSpace::Linear,
        body: "fn effect(uv: vec2<f32>) -> vec4<f32> {\n    let c = sample(uv);\n    return vec4<f32>(lut(c.rgb), c.a);\n}\n".into(),
        passes: 0,
    });
    let runtime = WgslEffectRuntime::new().expect("wgpu runtime");
    let pass = runtime.compile_package(&package).expect("compile lut passthrough");
    let (w, h) = (16u32, 16u32);
    let empty = BTreeMap::new();
    let defaults = BTreeMap::new();

    // grey128 through the identity 32^3 LUT must stay grey128 (±3 rounding).
    let grey = solid(w, h, [128, 128, 128, 255]);
    let out = render(&runtime, &pass, w, h, &grey, &empty, &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("lut identity grey128 -> {p:?}");
    assert_rgb("lut identity grey128", p, [128, 128, 128], TOL);
    assert_eq!(p[3], 255, "alpha passes through unchanged");

    // A saturated colour also passes straight through the identity table.
    let red = solid(w, h, [200, 40, 90, 255]);
    let out = render(&runtime, &pass, w, h, &red, &empty, &defaults, 0.0);
    let p = px(&out, w, w / 2, h / 2);
    eprintln!("lut identity red-ish -> {p:?}");
    assert_rgb("lut identity colour", p, [200, 40, 90], TOL);
}
