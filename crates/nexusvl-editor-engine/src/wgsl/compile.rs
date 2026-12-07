//! A package's shader, stitched into the host's contract and checked.
//!
//! Ported from Concat v0.2.13 `crates/concat-effects/src/shader.rs`
//! (AGPL-3.0-or-later — the same licence as this repository).
//!
//! The steps are Concat's: the package's own body is the module's first
//! part, the host's half follows it, the `Params` struct is aligned to 16
//! bytes, and the whole is parsed and validated by naga. What naga reports
//! about the `Params` struct is where each parameter lands in the uniform
//! buffer — the offsets are read from the module, never guessed.

use crate::effects::{EffectPackage, ParamType, WgslSpace};
use super::contract::Contract;

/// The smallest uniform buffer the host binds.
pub const MIN_PARAMS: usize = 16;

/// How many points a curve parameter holds.
pub const MAX_CURVE_POINTS: usize = 8;

/// Where one parameter lands in the uniform buffer.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    /// The parameter's key.
    pub key: String,
    /// Its byte offset in the uniform buffer.
    pub offset: usize,
    /// What it holds — a scalar, a vector or a curve.
    pub kind: ParamType,
}

/// A package's shader: stitched into the contract, checked by naga and laid
/// out.
#[derive(Debug, Clone)]
pub struct WgslShader {
    /// The package the shader belongs to.
    pub package: String,
    /// The stitched module.
    pub source: String,
    /// Where each declared parameter lands.
    pub slots: Vec<Slot>,
    /// The size of the uniform buffer, padded to 16 bytes.
    pub span: usize,
}

impl WgslShader {
    /// The shader of this package: its body stitched into the host's
    /// contract, parsed and validated by naga.
    ///
    /// The errors are the package's own, named: a package with no shader,
    /// a package written for the old format, one drawn in several passes
    /// and one whose body declares no `effect` are four different
    /// mistakes, and each is named.
    pub fn compile(package: &EffectPackage) -> Result<WgslShader, String> {
        let Some(spec) = package.wgsl.as_ref() else {
            return Err(format!(
                "the package '{}' has no WGSL backend",
                package.id
            ));
        };
        if spec.passes > 0 {
            return Err(format!(
                "the package '{}' is drawn in several passes — the host draws one pass today",
                package.id
            ));
        }
        if package.format != 2 {
            return Err(format!(
                "the package '{}' is written for format 1, whose pictures this engine does not \
                 draw: a picture package needs `format = 2`",
                package.id
            ));
        }
        let (source, slots, span) = stitch(package, spec.space, &spec.body)?;
        Ok(WgslShader {
            package: package.id.clone(),
            source,
            slots,
            span,
        })
    }

    /// The uniform buffer for these values — the parameters laid out to the
    /// offsets naga read, over a buffer of `span` bytes.
    pub fn params_bytes(
        &self,
        values: &std::collections::BTreeMap<String, f64>,
        defaults: &std::collections::BTreeMap<String, f64>,
    ) -> Vec<u8> {
        super::params::lay_params(&self.slots, self.span, values, defaults)
    }
}

/// Stitches `body` into the host's contract, parses and validates the
/// result with naga, and reads the `Params` struct for where each
/// declared parameter lands. Returns the finished module, the parameter
/// slots in declaration order, and the padded uniform span.
fn stitch(
    package: &EffectPackage,
    space: WgslSpace,
    body: &str,
) -> Result<(String, Vec<Slot>, usize), String> {
    if !body.contains("fn effect") {
        return Err("the shader declares no `fn effect(uv: vec2<f32>) -> vec4<f32>`".to_owned());
    }
    let declares_params = body
        .split("struct")
        .skip(1)
        .any(|rest| rest.trim_start().starts_with("Params"));
    let contract = match space {
        WgslSpace::Linear => Contract::Linear,
        WgslSpace::Display => Contract::Display,
        WgslSpace::Log => Contract::Log,
    };
    let host = contract.host();
    let mut source = String::with_capacity(host.len() + body.len() + 64);
    if !declares_params {
        // A package with no knobs still has to bind something.
        source.push_str("struct Params { _unused: f32 }\n");
    }
    source.push_str(body);
    source.push('\n');
    source.push_str(&host);
    align_params(&mut source);

    let module = naga::front::wgsl::parse_str(&source).map_err(|error| error.emit_to_string(&source))?;
    // The baseline capabilities and nothing more: a shader that needs an
    // extension is refused here, by name, rather than by whichever device
    // it first meets.
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    validator
        .validate(&module)
        .map_err(|error| error.emit_to_string(&source))?;

    let (members, span) = module
        .types
        .iter()
        .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
            (Some(name), naga::TypeInner::Struct { members, span }) if name == "Params" => {
                Some((members.clone(), *span as usize))
            }
            _ => None,
        })
        .ok_or_else(|| "the shader declares no `struct Params`".to_owned())?;

    let mut slots = Vec::new();
    for param in &package.params {
        let member = members
            .iter()
            .find(|member| member.name.as_deref() == Some(param.key.as_str()))
            .ok_or_else(|| format!("`Params` has no field `{}`", param.key))?;
        let inner = &module.types[member.ty].inner;
        // What the field holds: f32s a vector wide, or for a curve that
        // many vec4s.
        let (wanted, name) = match param.kind {
            ParamType::Point => (Width::Vector(2), "a vec2<f32>"),
            ParamType::Wheel => (Width::Vector(3), "a vec3<f32>"),
            ParamType::Color => (Width::Vector(4), "a vec4<f32>"),
            ParamType::Curve => (
                Width::Points(MAX_CURVE_POINTS as u32),
                "an array<vec4<f32>, 8>",
            ),
            _ => (Width::Vector(1), "an f32"),
        };
        let width = match inner {
            naga::TypeInner::Scalar(scalar) if is_f32(scalar) => Width::Vector(1),
            naga::TypeInner::Vector { size, scalar } if is_f32(scalar) => {
                Width::Vector(*size as u32)
            }
            naga::TypeInner::Array {
                base,
                size: naga::ArraySize::Constant(count),
                stride: 16,
            } if matches!(
                module.types[*base].inner,
                naga::TypeInner::Vector { size: naga::VectorSize::Quad, scalar } if is_f32(&scalar)
            ) =>
            {
                Width::Points(count.get())
            }
            _ => Width::Vector(0),
        };
        if width != wanted {
            return Err(format!("`Params.{}` must be {name}", param.key));
        }
        slots.push(Slot {
            key: param.key.clone(),
            offset: member.offset as usize,
            kind: param.kind,
        });
    }

    let span = span.max(MIN_PARAMS).div_ceil(16) * 16;
    Ok((source, slots, span))
}

/// Aligns `struct Params`' first field to 16, which makes the struct a
/// whole number of 16 bytes without moving a field: OpenGL ES binds
/// uniforms in whole 16s, and wgpu refuses a pipeline whose uniform is
/// not, so every effect failed on a phone with no Vulkan. The buffer
/// behind it is already padded to 16 (the span). A field the package
/// aligned itself is left as it is.
fn align_params(source: &mut String) {
    let Some(open) = source.match_indices("struct").find_map(|(at, _)| {
        // A declaration starts its line; a comment that names it does not.
        let line = &source[source[..at].rfind('\n').map_or(0, |n| n + 1)..at];
        if !line.trim().is_empty() {
            return None;
        }
        let rest = &source[at + "struct".len()..];
        let name = rest.trim_start();
        let after = name.strip_prefix("Params")?;
        if !after.starts_with(|c: char| c.is_whitespace() || c == '{') {
            return None;
        }
        Some(source.len() - after.len() + after.find('{')?)
    }) else {
        return;
    };
    let first = &source[open + 1..];
    let field = &first[..first.find(':').unwrap_or(first.len())];
    if !field.contains("@align") {
        source.insert_str(open + 1, " @align(16)");
    }
}

/// How many f32s a `Params` field holds: a scalar or vector's width, or a
/// curve's points.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Width {
    Vector(u32),
    Points(u32),
}

/// Whether this is a 32-bit float.
fn is_f32(scalar: &naga::Scalar) -> bool {
    scalar.kind == naga::ScalarKind::Float && scalar.width == 4
}
