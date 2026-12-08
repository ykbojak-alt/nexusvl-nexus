//! GPU golden test for WGSL effect runtime (batch 2).
//!
//! Requires a real GPU adapter. Run manually:
//! `cargo test -p nexusvl-editor-engine --features wgpu --test wgsl_gpu -- --ignored --nocapture`

#![cfg(feature = "wgpu")]

use nexusvl_editor_engine::effects::EffectCatalogue;
use nexusvl_editor_engine::wgsl::runtime::{WgslEffectRuntime, WgslFrameInput};
use std::collections::BTreeMap;

fn luma(r: u8, g: u8, b: u8) -> f64 {
    0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64
}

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
    let rgba = vec![255u8; (w * h * 4) as usize];
    let values = BTreeMap::new();
    // Use package-declared defaults (strength=50 for concat.vignette).
    let defaults: BTreeMap<String, f64> = package
        .params
        .iter()
        .map(|p| (p.key.clone(), p.default))
        .collect();

    let out = runtime
        .render_rgba(
            &pass,
            WgslFrameInput {
                rgba: &rgba,
                width: w,
                height: h,
                time: 0.0,
                intensity: 1.0,
                clip_time: 0.0,
                values: &values,
                defaults: &defaults,
            },
        )
        .expect("render vignette");

    assert_eq!(out.len(), rgba.len());
    let px = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [out[i], out[i + 1], out[i + 2], out[i + 3]]
    };

    let center = px(w / 2, h / 2);
    let corner = px(0, 0);
    let center_luma = luma(center[0], center[1], center[2]);
    let corner_luma = luma(corner[0], corner[1], corner[2]);

    eprintln!("center RGBA={center:?} luma={center_luma:.2}");
    eprintln!("corner RGBA={corner:?} luma={corner_luma:.2}");
    eprintln!("delta={:.2}", center_luma - corner_luma);

    // Center should remain near white.
    assert!(center[0] >= 245 && center[1] >= 245 && center[2] >= 245, "center should stay near white: {center:?}");
    assert_eq!(center[3], 255, "center alpha");

    // Corner should be visibly darkened.
    assert!(corner[0] <= 120 && corner[1] <= 120 && corner[2] <= 120, "corner should be darkened: {corner:?}");
    assert_eq!(corner[3], 255, "corner alpha");

    // Relative invariant (robust across backends).
    assert!(corner_luma < center_luma - 80.0, "corner must be much darker than center: corner={corner_luma} center={center_luma}");
}
