//! The WGSL host (W-075, track C).
//!
//! A package's shader is stitched into the host's contract and handed to
//! naga, which parses and validates it — no GPU involved. What these
//! tests hold the host to:
//!
//! - every shader package that ships with the engine compiles and
//!   validates;
//! - every parameter the manifest declares lands in the uniform buffer,
//!   at an offset naga read from the module;
//! - the bytes written for a parameter land exactly there;
//! - the mistakes are named: no shader, the old format, several passes.

use nexusvl_editor_engine::effects::{
    EffectCatalogue, EffectPackage, EffectParam, PackageKind, ParamType, WgslSpace, WgslSpec,
};
use nexusvl_editor_engine::wgsl::compile::WgslShader;
use nexusvl_editor_engine::wgsl::params::{curve_points, monotone_slopes};
use std::collections::BTreeMap;

/// Every package of the catalogue that carries a shader.
fn shader_packages() -> Vec<EffectPackage> {
    EffectCatalogue::builtin()
        .packages()
        .filter(|package| package.wgsl.is_some())
        .cloned()
        .collect()
}

#[test]
fn every_builtin_shader_package_compiles_and_validates() {
    let packages = shader_packages();
    assert!(
        packages.len() >= 6,
        "the engine ships the WGSL packages of Concat — got {}",
        packages.len()
    );
    for package in &packages {
        let shader = WgslShader::compile(package)
            .unwrap_or_else(|error| panic!("{}: {error}", package.id));
        assert!(
            shader.source.contains("fn effect(uv: vec2<f32>) -> vec4<f32>"),
            "{}: the stitched module has no entry point",
            package.id
        );
        assert!(
            shader
                .source
                .contains("@group(1) @binding(1) var<uniform> params: Params;"),
            "{}: the stitched module binds no parameters",
            package.id
        );
    }
}

#[test]
fn every_declared_parameter_lands_in_the_uniform_buffer() {
    for package in shader_packages() {
        let shader = WgslShader::compile(&package).expect("the package compiles");
        assert_eq!(
            shader.slots.len(),
            package.params.len(),
            "{}: every declared parameter has a slot",
            package.id
        );
        let mut offsets: Vec<usize> = shader.slots.iter().map(|slot| slot.offset).collect();
        offsets.sort_unstable();
        offsets.dedup();
        assert_eq!(
            offsets.len(),
            shader.slots.len(),
            "{}: two parameters share an offset",
            package.id
        );
        for slot in &shader.slots {
            assert!(
                slot.offset + 4 <= shader.span,
                "{}: the parameter '{}' falls outside the buffer",
                package.id,
                slot.key
            );
            assert!(
                shader.span % 16 == 0,
                "{}: the buffer is not a whole number of 16 bytes",
                package.id
            );
            let param = package
                .params
                .iter()
                .find(|param| param.key == slot.key)
                .unwrap_or_else(|| panic!("{}: the slot has no parameter", package.id));
            assert_eq!(param.kind, slot.kind, "{}: the slot's kind", package.id);
        }
    }
}

#[test]
fn a_parameter_value_lands_where_the_module_says() {
    let package = EffectCatalogue::builtin()
        .get("concat.vignette")
        .expect("the package ships with the engine")
        .clone();
    let shader = WgslShader::compile(&package).expect("the package compiles");
    let slot = shader
        .slots
        .iter()
        .find(|slot| slot.key == "strength")
        .expect("the package declares the parameter");

    let mut values = BTreeMap::new();
    values.insert("strength".to_owned(), 42.0);
    let defaults = BTreeMap::new();
    let bytes = shader.params_bytes(&values, &defaults);

    let at = slot.offset;
    let read = f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    assert_eq!(read, 42.0, "the value lands at the offset naga read");
}

#[test]
fn a_parameter_without_a_value_reads_its_default() {
    let package = EffectCatalogue::builtin()
        .get("concat.vignette")
        .expect("the package ships with the engine")
        .clone();
    let shader = WgslShader::compile(&package).expect("the package compiles");
    let slot = shader
        .slots
        .iter()
        .find(|slot| slot.key == "strength")
        .expect("the package declares the parameter");

    let mut defaults = BTreeMap::new();
    defaults.insert("strength".to_owned(), 50.0);
    let bytes = shader.params_bytes(&BTreeMap::new(), &defaults);
    let at = slot.offset;
    let read = f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    assert_eq!(read, 50.0, "the default lands where the value would");
}

#[test]
fn a_curve_with_no_points_is_the_straight_line() {
    let points = curve_points(&BTreeMap::new(), "luma");
    assert_eq!(points, vec![(0.0, 0.0), (1.0, 1.0)]);
    let slopes = monotone_slopes(&points);
    assert_eq!(slopes.len(), 2);
    assert!((slopes[0] - 1.0).abs() < 1e-6);
    assert!((slopes[1] - 1.0).abs() < 1e-6);
}

#[test]
fn a_curve_through_its_points_keeps_them() {
    let mut values = BTreeMap::new();
    values.insert("luma.0.x".to_owned(), 0.0);
    values.insert("luma.0.y".to_owned(), 0.0);
    values.insert("luma.1.x".to_owned(), 1.0);
    values.insert("luma.1.y".to_owned(), 0.5);
    let points = curve_points(&values, "luma");
    assert_eq!(points, vec![(0.0, 0.0), (1.0, 0.5)]);
}

/// A package with a body that is not a shader.
fn broken_package(body: &str) -> EffectPackage {
    EffectPackage {
        format: 2,
        id: "test.broken".to_owned(),
        name: "Broken".to_owned(),
        kind: PackageKind::Effect,
        category: "Test".to_owned(),
        order: 0,
        intensity: None,
        description: String::new(),
        aliases: Vec::new(),
        params: Vec::new(),
        ffmpeg: None,
        wgsl: Some(WgslSpec {
            entry: "effect.wgsl".to_owned(),
            space: WgslSpace::Linear,
            body: body.to_owned(),
            passes: 0,
        }),
    }
}

#[test]
fn a_body_without_an_entry_point_is_named() {
    let error = WgslShader::compile(&broken_package("fn other() -> f32 { return 1.0; }"))
        .expect_err("the body declares no effect");
    assert!(error.contains("fn effect"), "{error}");
}

#[test]
fn a_package_of_the_old_format_is_named() {
    let mut package = broken_package("fn effect(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, 0.0, 1.0); }");
    package.format = 1;
    let error = WgslShader::compile(&package).expect_err("the package is format 1");
    assert!(error.contains("format 1"), "{error}");
}

#[test]
fn a_package_drawn_in_several_passes_is_named() {
    let mut package = broken_package("fn effect(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, 0.0, 1.0); }");
    if let Some(spec) = package.wgsl.as_mut() {
        spec.passes = 2;
    }
    let error = WgslShader::compile(&package).expect_err("the package has several passes");
    assert!(error.contains("several passes"), "{error}");
}

#[test]
fn a_package_with_no_shader_is_named() {
    let package = EffectPackage {
        format: 2,
        id: "test.none".to_owned(),
        name: "None".to_owned(),
        kind: PackageKind::Effect,
        category: "Test".to_owned(),
        order: 0,
        intensity: None,
        description: String::new(),
        aliases: Vec::new(),
        params: Vec::new(),
        ffmpeg: None,
        wgsl: None,
    };
    let error = WgslShader::compile(&package).expect_err("the package has no shader");
    assert!(error.contains("no WGSL backend"), "{error}");
}

#[test]
fn a_parameter_of_the_wrong_width_is_named() {
    let mut package = broken_package(
        "struct Params { amount: f32 }\nfn effect(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(uv, 0.0, 1.0); }",
    );
    package.params = vec![EffectParam {
        key: "amount".to_owned(),
        label: "Amount".to_owned(),
        group: String::new(),
        kind: ParamType::Color,
        min: None,
        max: None,
        default: 0.0,
        step: None,
        unit: String::new(),
        animate: false,
        values: Vec::new(),
        labels: Vec::new(),
    }];
    let error = WgslShader::compile(&package).expect_err("the parameter is an f32, not a vec4");
    assert!(error.contains("vec4"), "{error}");
}
