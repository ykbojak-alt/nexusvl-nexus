//! Effect packages — the ~effect.toml~ format (W-073-P4-ENGINE-M1).
//!
//! Port of the parts of Concat's ~concat-effects~ crate we can render
//! today: the manifest model, the ffmpeg backend and the chain
//! compiler. The visual packages of Concat are WGSL shaders (all 44
//! ~effect~ and all 57 ~filter~ ones), so only the 25 ~audio~ packages
//! have an ffmpeg chain — see the wave report for the numbers.
//!
//! A package is a folder with an ~effect.toml~:
//!
//! ~[effect]~ — id, name, kind, category, order, intensity, description.
//! ~[[param]]~ — key, label, group, type, min, max, default, step, unit.
//! ~[ffmpeg]~ — ~let~ (named intermediate expressions) + ~chain~ (the
//! ffmpeg filter template with ~{expression}~ slots).
//!
//! The chain compiler follows Concat's semantics: a parameter's value
//! comes from the applied set, else from the package default; the
//! environment also holds ~index~ (the fragment's position in the
//! clip's chain); the ~let~ bindings are evaluated in order; then every
//! slot of the template is evaluated.

use crate::effects_expr::{self, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// What a package does — Concat's ~Kind~.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageKind {
    /// A video effect: image in, image out.
    #[default]
    Effect,
    /// A colour look: one intensity knob.
    Filter,
    /// Audio treatment.
    Audio,
    /// A transition between two clips.
    Transition,
    /// A source generator.
    Generator,
}

impl PackageKind {
    /// The kind as the catalogue spells it.
    pub fn as_str(&self) -> &'static str {
        match self {
            PackageKind::Effect => "effect",
            PackageKind::Filter => "filter",
            PackageKind::Audio => "audio",
            PackageKind::Transition => "transition",
            PackageKind::Generator => "generator",
        }
    }

    /// Whether the package treats sound — it belongs to the audio chain
    /// of a clip.
    pub fn is_audio(&self) -> bool {
        matches!(self, PackageKind::Audio)
    }

    /// Whether the package treats picture — it belongs to the video
    /// chain of a clip.
    pub fn is_video(&self) -> bool {
        !self.is_audio()
    }
}

/// The kind of a parameter control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParamType {
    #[default]
    Float,
    Int,
    Bool,
    Enum,
    Color,
    Point,
    Wheel,
    Curve,
}

/// One ~[[param]]~.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectParam {
    /// The name the backend reads and the document stores.
    pub key: String,
    /// What the control is labelled.
    #[serde(default)]
    pub label: String,
    /// The subhead the control sits under in a grouped panel.
    #[serde(default)]
    pub group: String,
    /// The control kind.
    #[serde(default)]
    pub kind: ParamType,
    /// Lower bound.
    #[serde(default)]
    pub min: Option<f64>,
    /// Upper bound.
    #[serde(default)]
    pub max: Option<f64>,
    /// The value the document stores when the user never touched it.
    #[serde(default)]
    pub default: f64,
    /// Step of the control; 0 = continuous.
    #[serde(default)]
    pub step: Option<f64>,
    /// Unit label (~%, ~dB~, ~K~, ~s~).
    #[serde(default)]
    pub unit: String,
    /// Whether the param can take keyframes.
    #[serde(default)]
    pub animate: bool,
    /// The choices of an enum param.
    #[serde(default)]
    pub values: Vec<f64>,
    /// Their labels, in the same order.
    #[serde(default)]
    pub labels: Vec<String>,
}

/// The ~[ffmpeg]~ table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegSpec {
    /// Named intermediate expressions, ~"name = expression"~, evaluated
    /// in order before the chain.
    #[serde(default, rename = "let")]
    pub lets: Vec<String>,
    /// The chain template: ffmpeg filter syntax with ~{expression}~ slots.
    pub chain: String,
}

/// The colour space a format 2 shader works in — what its ~sample()~
/// hands it and what its result is read back as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WgslSpace {
    /// The working space as it is: linear light, 1.0 the white of an SDR
    /// picture.
    #[default]
    Linear,
    /// The display encoding: BT.1886's 2.4 gamma over the working space,
    /// SDR white at 1.0, nothing clipped.
    Display,
    /// Log: ACEScct's curve over the working space.
    Log,
}

/// The ~[wgsl]~ table: the shader file beside the manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WgslSpec {
    /// The shader file, beside the manifest. It declares
    /// ~fn effect(uv: vec2<f32>) -> vec4<f32>~.
    pub entry: String,
    /// The space the shader works in.
    #[serde(default)]
    pub space: WgslSpace,
    /// The shader's own source — filled in by the catalogue, which reads
    /// the file beside the manifest. Empty until then.
    #[serde(default)]
    pub body: String,
    /// The passes drawn before ~effect~, each into a picture of its own.
    /// A package with more than one pass is not drawn by the host yet.
    #[serde(default)]
    pub passes: usize,
}

/// A parsed ~effect.toml~.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectPackage {
    /// The package format the file is written for (2 today).
    #[serde(default)]
    pub format: u32,
    /// Identity: ~author.name~.
    pub id: String,
    /// The display name.
    #[serde(default)]
    pub name: String,
    /// What the package does.
    #[serde(default)]
    pub kind: PackageKind,
    /// The group in the catalogue.
    #[serde(default)]
    pub category: String,
    /// Sort order inside the category.
    #[serde(default)]
    pub order: i64,
    /// The key of the param that acts as the package intensity.
    #[serde(default)]
    pub intensity: Option<String>,
    /// One line about what it does.
    #[serde(default)]
    pub description: String,
    /// Other names the package answers to.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// The parameters.
    #[serde(default)]
    pub params: Vec<EffectParam>,
    /// The ffmpeg backend, when the package has one.
    #[serde(default)]
    pub ffmpeg: Option<FfmpegSpec>,
    /// The WGSL backend, when the package has one — Concat's visual
    /// packages are shaders, not ffmpeg chains.
    #[serde(default)]
    pub wgsl: Option<WgslSpec>,
}

impl EffectPackage {
    /// Every declared parameter: the value in ~set~, or the default.
    /// Keys the package does not own are dropped.
    pub fn resolve(&self, set: &BTreeMap<String, f64>) -> BTreeMap<String, f64> {
        let mut values = BTreeMap::new();
        for param in &self.params {
            let value = set.get(&param.key).copied().unwrap_or(param.default);
            values.insert(param.key.clone(), value);
        }
        values
    }

    /// The ffmpeg fragment for these parameters, or ~None~ when the
    /// package has no ffmpeg backend.
    ///
    /// ~index~ is the fragment's position in the clip's chain.
    pub fn ffmpeg_fragment(
        &self,
        set: &BTreeMap<String, f64>,
        index: usize,
    ) -> Result<Option<String>, String> {
        self.ffmpeg_fragment_with_env(set, index, &BTreeMap::new())
    }

    /// The ffmpeg fragment with extra environment values in scope —
    /// the export hands the chain the frame size it runs at
    /// (~width~/~height~), so a package can size its own output.
    ///
    /// The extra values win over a parameter of the same name: the
    /// context is the truth.
    pub fn ffmpeg_fragment_with_env(
        &self,
        set: &BTreeMap<String, f64>,
        index: usize,
        extra: &BTreeMap<String, f64>,
    ) -> Result<Option<String>, String> {
        let Some(chain) = &self.ffmpeg else {
            return Ok(None);
        };
        let mut env: BTreeMap<String, Value> = self
            .resolve(set)
            .into_iter()
            .map(|(key, value)| (key, Value::Float(value)))
            .collect();
        env.insert("index".to_owned(), Value::Int(index as i64));
        for (key, value) in extra {
            env.insert(key.clone(), Value::Float(*value));
        }
        for spec in &chain.lets {
            let (name, expression) = spec
                .split_once('=')
                .ok_or_else(|| format!("let {spec:?} is not 'name = expression'"))?;
            let name = name.trim().to_owned();
            let expr = effects_expr::parse(expression.trim())
                .map_err(|e| format!("let {name}: {e}"))?;
            let value =
                effects_expr::eval(&expr, &env).map_err(|e| format!("let {name}: {e}"))?;
            env.insert(name, value);
        }
        let rendered = render_template(&chain.chain, &env).map_err(|e| format!("chain: {e}"))?;
        Ok(Some(rendered))
    }
}

/// The template with every slot evaluated against ~env~.
fn render_template(template: &str, env: &BTreeMap<String, Value>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after
            .find('}')
            .ok_or_else(|| "unclosed { in chain template".to_owned())?;
        let expr = effects_expr::parse(after[..end].trim())?;
        let value = effects_expr::eval(&expr, env)?;
        out.push_str(&value.to_string());
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Every package this build knows about.
#[derive(Debug, Clone, Default)]
pub struct EffectCatalogue {
    packages: BTreeMap<String, EffectPackage>,
    /// Packages that failed to parse (the message is the reason).
    pub warnings: Vec<String>,
}

/// The packages that ship with the engine: the audio packages of
/// Concat v0.2.13 (AGPL-3.0-or-later — see the README beside them) and
/// our own ~nexus.*~ packages, which are the first visual packages with
/// an ffmpeg chain (Concat's visual ones are WGSL shaders).
const BUILTIN: &[(&str, &str)] = &[
    ("nexus.adjust", include_str!("../assets/effects/nexus.adjust/effect.toml")),
    ("nexus.blur", include_str!("../assets/effects/nexus.blur/effect.toml")),
    ("nexus.chroma-shift", include_str!("../assets/effects/nexus.chroma-shift/effect.toml")),
    ("nexus.cutout", include_str!("../assets/effects/nexus.cutout/effect.toml")),
    ("nexus.grayscale", include_str!("../assets/effects/nexus.grayscale/effect.toml")),
    ("nexus.grain", include_str!("../assets/effects/nexus.grain/effect.toml")),
    ("nexus.ink", include_str!("../assets/effects/nexus.ink/effect.toml")),
    ("nexus.pixelate", include_str!("../assets/effects/nexus.pixelate/effect.toml")),
    ("nexus.sepia", include_str!("../assets/effects/nexus.sepia/effect.toml")),
    ("nexus.sharpen", include_str!("../assets/effects/nexus.sharpen/effect.toml")),
    ("nexus.temperature", include_str!("../assets/effects/nexus.temperature/effect.toml")),
    ("nexus.vignette", include_str!("../assets/effects/nexus.vignette/effect.toml")),
    ("concat.bass", include_str!("../assets/effects/concat.bass/effect.toml")),
    ("concat.bright", include_str!("../assets/effects/concat.bright/effect.toml")),
    ("concat.cathedral", include_str!("../assets/effects/concat.cathedral/effect.toml")),
    ("concat.chipmunk", include_str!("../assets/effects/concat.chipmunk/effect.toml")),
    ("concat.deep", include_str!("../assets/effects/concat.deep/effect.toml")),
    ("concat.denoise", include_str!("../assets/effects/concat.denoise/effect.toml")),
    ("concat.distorted", include_str!("../assets/effects/concat.distorted/effect.toml")),
    ("concat.echo", include_str!("../assets/effects/concat.echo/effect.toml")),
    ("concat.enhance-voice", include_str!("../assets/effects/concat.enhance-voice/effect.toml")),
    ("concat.hall", include_str!("../assets/effects/concat.hall/effect.toml")),
    ("concat.lofi", include_str!("../assets/effects/concat.lofi/effect.toml")),
    ("concat.loudness", include_str!("../assets/effects/concat.loudness/effect.toml")),
    ("concat.megaphone", include_str!("../assets/effects/concat.megaphone/effect.toml")),
    ("concat.pitch", include_str!("../assets/effects/concat.pitch/effect.toml")),
    ("concat.plate", include_str!("../assets/effects/concat.plate/effect.toml")),
    ("concat.radio", include_str!("../assets/effects/concat.radio/effect.toml")),
    ("concat.robot", include_str!("../assets/effects/concat.robot/effect.toml")),
    ("concat.room", include_str!("../assets/effects/concat.room/effect.toml")),
    ("concat.stadium", include_str!("../assets/effects/concat.stadium/effect.toml")),
    ("concat.sweet", include_str!("../assets/effects/concat.sweet/effect.toml")),
    ("concat.telephone", include_str!("../assets/effects/concat.telephone/effect.toml")),
    ("concat.treble", include_str!("../assets/effects/concat.treble/effect.toml")),
    ("concat.underwater", include_str!("../assets/effects/concat.underwater/effect.toml")),
    ("concat.vinyl", include_str!("../assets/effects/concat.vinyl/effect.toml")),
    ("concat.whisper", include_str!("../assets/effects/concat.whisper/effect.toml")),
    ("concat.adjust", include_str!("../assets/effects/concat.adjust/effect.toml")),
    ("concat.flicker", include_str!("../assets/effects/concat.flicker/effect.toml")),
    ("concat.posterize", include_str!("../assets/effects/concat.posterize/effect.toml")),
    ("concat.remove-black", include_str!("../assets/effects/concat.remove-black/effect.toml")),
    ("concat.vignette", include_str!("../assets/effects/concat.vignette/effect.toml")),
    ("concat.white-balance", include_str!("../assets/effects/concat.white-balance/effect.toml")),
];

/// The shaders of the built-in WGSL packages — Concat's visual packages,
/// copied verbatim beside their manifests (see the README beside them).
/// The host stitches each of them into the contract and compiles it.
const BUILTIN_WGSL: &[(&str, &str)] = &[
    (
        "concat.adjust",
        include_str!("../assets/effects/concat.adjust/effect.wgsl"),
    ),
    (
        "concat.flicker",
        include_str!("../assets/effects/concat.flicker/effect.wgsl"),
    ),
    (
        "concat.posterize",
        include_str!("../assets/effects/concat.posterize/effect.wgsl"),
    ),
    (
        "concat.remove-black",
        include_str!("../assets/effects/concat.remove-black/effect.wgsl"),
    ),
    (
        "concat.vignette",
        include_str!("../assets/effects/concat.vignette/effect.wgsl"),
    ),
    (
        "concat.white-balance",
        include_str!("../assets/effects/concat.white-balance/effect.wgsl"),
    ),
];

impl EffectCatalogue {
    /// The packages that ship with the engine.
    pub fn builtin() -> EffectCatalogue {
        let mut catalogue = EffectCatalogue::default();
        for (id, text) in BUILTIN {
            match parse_effect_toml(text) {
                Ok(mut package) => {
                    if let Some(spec) = package.wgsl.as_mut() {
                        spec.body = BUILTIN_WGSL
                            .iter()
                            .find(|(pkg, _)| *pkg == package.id)
                            .map(|(_, body)| (*body).to_owned())
                            .unwrap_or_default();
                    }
                    catalogue.packages.insert(package.id.clone(), package.clone());
                    for alias in package.aliases.clone() {
                        catalogue.packages.insert(alias, package.clone());
                    }
                }
                Err(error) => catalogue.warnings.push(format!("builtin {id}: {error}")),
            }
        }
        catalogue
    }

    /// The built-in packages plus the project's own — the project's
    /// package wins over a built-in of the same id.
    pub fn for_project(dir: &Path) -> EffectCatalogue {
        let mut catalogue = EffectCatalogue::builtin();
        let project = EffectCatalogue::load_dir(dir);
        catalogue.warnings.extend(project.warnings.iter().cloned());
        for (id, package) in project.packages {
            catalogue.packages.insert(id, package);
        }
        catalogue
    }

    /// The package with this id (or alias).
    pub fn get(&self, id: &str) -> Option<&EffectPackage> {
        self.packages.get(id)
    }

    /// Every package, ordered by id.
    pub fn packages(&self) -> impl Iterator<Item = &EffectPackage> {
        self.packages.values()
    }

    /// Load every package folder under ~dir~ (each with an
    /// ~effect.toml~). A folder that fails to parse becomes a warning,
    /// never a hard error: one broken package must not sink the export.
    pub fn load_dir(dir: &Path) -> EffectCatalogue {
        let mut catalogue = EffectCatalogue::default();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return catalogue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let manifest = path.join("effect.toml");
            let Ok(text) = std::fs::read_to_string(&manifest) else {
                continue;
            };
            match parse_effect_toml(&text) {
                Ok(mut package) => {
                    // A package with a shader carries it beside the
                    // manifest: read the body in, so the host has
                    // something to stitch.
                    if let Some(spec) = package.wgsl.as_mut() {
                        let shader = path.join(&spec.entry);
                        match std::fs::read_to_string(&shader) {
                            Ok(body) => spec.body = body,
                            Err(error) => catalogue.warnings.push(format!(
                                "{}: cannot read the shader {}: {error}",
                                manifest.display(),
                                shader.display()
                            )),
                        }
                    }
                    catalogue.packages.insert(package.id.clone(), package.clone());
                    for alias in package.aliases.clone() {
                        catalogue.packages.insert(alias, package.clone());
                    }
                }
                Err(error) => catalogue
                    .warnings
                    .push(format!("{}: {error}", manifest.display())),
            }
        }
        catalogue
    }
}

/// Parse an ~effect.toml~.
pub fn parse_effect_toml(text: &str) -> Result<EffectPackage, String> {
    let doc = parse_toml(text)?;
    let effect = doc.tables.get("effect").cloned().unwrap_or_default();
    let package = EffectPackage {
        format: doc
            .root
            .get("format")
            .and_then(|v| v.as_i64())
            .unwrap_or(1) as u32,
        id: string_of(&effect, "id"),
        name: string_of(&effect, "name"),
        kind: effect
            .get("kind")
            .and_then(|v| v.as_str())
            .map(parse_kind)
            .unwrap_or(PackageKind::Effect),
        category: string_of(&effect, "category"),
        order: effect.get("order").and_then(|v| v.as_i64()).unwrap_or(0),
        intensity: effect
            .get("intensity")
            .and_then(|v| v.as_str())
            .map(str::to_owned),
        description: string_of(&effect, "description"),
        aliases: effect
            .get("aliases")
            .and_then(|v| v.as_array())
            .map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default(),
        params: doc
            .arrays
            .get("param")
            .map(|tables| tables.iter().map(parse_param).collect())
            .unwrap_or_default(),
        ffmpeg: doc.tables.get("ffmpeg").map(|table| FfmpegSpec {
            lets: table
                .get("let")
                .and_then(|v| v.as_array())
                .map(|items| {
                    items.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
                })
                .unwrap_or_default(),
            chain: string_of(table, "chain"),
        }),
        wgsl: doc.tables.get("wgsl").map(|table| WgslSpec {
            entry: string_of(table, "entry"),
            space: table
                .get("space")
                .and_then(|v| v.as_str())
                .map(parse_wgsl_space)
                .unwrap_or_default(),
            body: String::new(),
            passes: doc
                .arrays
                .get("wgsl.pass")
                .map(|tables| tables.len())
                .unwrap_or_default(),
        }),
    };
    if package.id.is_empty() {
        return Err("missing [effect].id".to_owned());
    }
    Ok(package)
}

fn parse_param(table: &BTreeMap<String, TomlValue>) -> EffectParam {
    EffectParam {
        key: string_of(table, "key"),
        label: string_of(table, "label"),
        group: string_of(table, "group"),
        kind: table
            .get("type")
            .and_then(|v| v.as_str())
            .map(parse_param_type)
            .unwrap_or(ParamType::Float),
        min: table.get("min").and_then(|v| v.as_f64()),
        max: table.get("max").and_then(|v| v.as_f64()),
        default: table.get("default").and_then(|v| v.as_f64()).unwrap_or(0.0),
        step: table.get("step").and_then(|v| v.as_f64()),
        unit: string_of(table, "unit"),
        animate: table.get("animate").and_then(|v| v.as_bool()).unwrap_or(false),
        values: table
            .get("values")
            .and_then(|v| v.as_array())
            .map(|items| items.iter().filter_map(|v| v.as_f64()).collect())
            .unwrap_or_default(),
        labels: table
            .get("labels")
            .and_then(|v| v.as_array())
            .map(|items| {
                items.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
            })
            .unwrap_or_default(),
    }
}

fn parse_kind(text: &str) -> PackageKind {
    match text {
        "filter" => PackageKind::Filter,
        "audio" => PackageKind::Audio,
        "transition" => PackageKind::Transition,
        "generator" => PackageKind::Generator,
        _ => PackageKind::Effect,
    }
}

fn parse_wgsl_space(text: &str) -> WgslSpace {
    match text {
        "display" => WgslSpace::Display,
        "log" => WgslSpace::Log,
        _ => WgslSpace::Linear,
    }
}

fn parse_param_type(text: &str) -> ParamType {
    match text {
        "int" => ParamType::Int,
        "bool" => ParamType::Bool,
        "enum" => ParamType::Enum,
        "color" => ParamType::Color,
        "point" => ParamType::Point,
        "wheel" => ParamType::Wheel,
        "curve" => ParamType::Curve,
        _ => ParamType::Float,
    }
}

fn string_of(table: &BTreeMap<String, TomlValue>, key: &str) -> String {
    table
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_owned()
}

// ─── a small TOML reader ───────────────────────────────────────────────────
//
// The manifest format is a narrow slice of TOML: tables, arrays of
// tables, and scalar/array values. A full TOML parser would be a
// dependency we do not need for a format we read ourselves.

#[derive(Clone, PartialEq, Debug)]
enum TomlValue {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Array(Vec<TomlValue>),
    /// An inline table: ~{ key = value, … }~.
    Table(BTreeMap<String, TomlValue>),
}

impl TomlValue {
    fn as_str(&self) -> Option<&str> {
        match self {
            TomlValue::Str(s) => Some(s),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match self {
            TomlValue::Int(n) => Some(*n),
            TomlValue::Float(x) => Some(*x as i64),
            _ => None,
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match self {
            TomlValue::Int(n) => Some(*n as f64),
            TomlValue::Float(x) => Some(*x),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            TomlValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[TomlValue]> {
        match self {
            TomlValue::Array(items) => Some(items),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
struct TomlDoc {
    root: BTreeMap<String, TomlValue>,
    tables: BTreeMap<String, BTreeMap<String, TomlValue>>,
    arrays: BTreeMap<String, Vec<BTreeMap<String, TomlValue>>>,
}

/// Read the manifest slice of TOML.
fn parse_toml(text: &str) -> Result<TomlDoc, String> {
    let mut doc = TomlDoc::default();
    let mut current: Option<(String, bool)> = None;
    let mut lines = text.lines().peekable();
    while let Some(raw) = lines.next() {
        let line = strip_comment(raw).trim().to_string();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
            let name = name.trim().to_owned();
            doc.arrays.entry(name.clone()).or_default().push(BTreeMap::new());
            current = Some((name, true));
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let name = name.trim().to_owned();
            doc.tables.entry(name.clone()).or_default();
            current = Some((name, false));
            continue;
        }
        let (key, mut value_text) = split_key_value(&line)?;
        let key = key.trim().trim_matches('"').to_owned();
        value_text = value_text.trim().to_owned();
        // An array may span lines.
        if value_text.starts_with('[') && !brackets_balanced(&value_text) {
            while let Some(next) = lines.next() {
                let next = strip_comment(next).trim().to_owned();
                value_text.push(' ');
                value_text.push_str(&next);
                if brackets_balanced(&value_text) {
                    break;
                }
            }
        }
        let value = parse_toml_value(&value_text)?;
        match &current {
            None => {
                doc.root.insert(key, value);
            }
            Some((name, true)) => {
                if let Some(tables) = doc.arrays.get_mut(name) {
                    if let Some(last) = tables.last_mut() {
                        last.insert(key, value);
                    }
                }
            }
            Some((name, false)) => {
                if let Some(table) = doc.tables.get_mut(name) {
                    table.insert(key, value);
                }
            }
        }
    }
    Ok(doc)
}

/// Drop a trailing comment (outside strings).
fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' if !escaped => in_string = !in_string,
            '\\' if in_string => escaped = !escaped,
            _ => escaped = false,
        }
        if c == '#' && !in_string {
            return &line[..i];
        }
    }
    line
}

/// Split ~key = value~ at the first ~ =~ outside a string.
fn split_key_value(line: &str) -> Result<(String, String), String> {
    let mut in_string = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' if !escaped => in_string = !in_string,
            '\\' if in_string => escaped = !escaped,
            _ => escaped = false,
        }
        if c == '=' && !in_string {
            return Ok((line[..i].to_owned(), line[i + 1..].to_owned()));
        }
    }
    Err(format!("expected 'key = value', got {line:?}"))
}

/// Whether every ~[~ is closed by a ~]~ outside strings.
fn brackets_balanced(text: &str) -> bool {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for c in text.chars() {
        match c {
            '"' if !escaped => in_string = !in_string,
            '\\' if in_string => escaped = !escaped,
            _ => escaped = false,
        }
        if in_string {
            continue;
        }
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    depth <= 0
}

fn parse_toml_value(text: &str) -> Result<TomlValue, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("empty value".to_owned());
    }
    // An inline table: { key = value, key = value }. Concat's manifests
    // carry one in their [card] table.
    if let Some(rest) = text.strip_prefix('{') {
        let inner = rest
            .strip_suffix('}')
            .ok_or_else(|| format!("unclosed inline table {text:?}"))?;
        let mut table = BTreeMap::new();
        for part in split_top_level(inner) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let (key, value) = split_key_value(part)?;
            table.insert(key.trim().trim_matches('"').to_owned(), parse_toml_value(&value)?);
        }
        return Ok(TomlValue::Table(table));
    }
    if let Some(rest) = text.strip_prefix('[') {
        let inner = rest
            .strip_suffix(']')
            .ok_or_else(|| format!("unclosed array {text:?}"))?;
        let mut items = Vec::new();
        for part in split_top_level(inner) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            items.push(parse_toml_value(part)?);
        }
        return Ok(TomlValue::Array(items));
    }
    if text.starts_with('"') {
        let inner = text
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .ok_or_else(|| format!("unclosed string {text:?}"))?;
        return Ok(TomlValue::Str(unescape(inner)));
    }
    match text {
        "true" => return Ok(TomlValue::Bool(true)),
        "false" => return Ok(TomlValue::Bool(false)),
        _ => {}
    }
    if let Ok(n) = text.parse::<i64>() {
        return Ok(TomlValue::Int(n));
    }
    if let Ok(x) = text.parse::<f64>() {
        return Ok(TomlValue::Float(x));
    }
    Err(format!("cannot read value {text:?}"))
}

/// Split on ~,~ at the top level (outside strings and brackets).
fn split_top_level(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for c in text.chars() {
        match c {
            '"' if !escaped => in_string = !in_string,
            '\\' if in_string => escaped = !escaped,
            _ => escaped = false,
        }
        if in_string {
            current.push(c);
            continue;
        }
        match c {
            '[' | '{' => {
                depth += 1;
                current.push(c);
            }
            ']' | '}' => {
                depth -= 1;
                current.push(c);
            }
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    parts
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const VINYL: &str = r#"
format = 2

[effect]
id = "concat.vinyl"
name = "Vinyl"
kind = "audio"
category = "Tone"
order = 24
intensity = "warmth"
aliases = ["record", "gramophone"]
description = "Warm, vintage turntable character with band-limited sound."

[[param]]
key = "warmth"
label = "Warmth"
min = 0
max = 10
default = 5
step = 0.5

[ffmpeg]
chain = "highpass=f=250,lowpass=f=5000,equalizer=f=1200:t=q:w=1.5:g={fixed(2 + warmth * 0.4, 2)},alimiter=limit=0.95"
"#;

    const CATHEDRAL: &str = r#"
[effect]
id = "concat.cathedral"
name = "Cathedral"
kind = "audio"
category = "Space"
order = 34
intensity = "size"

[[param]]
key = "size"
label = "Size"
min = 0
max = 100
default = 55
step = 1
unit = "%"

[ffmpeg]
let = [
  "scale = 0.5 + (size / 100) * 1.5",
]
chain = "aecho=0.8:0.9:{round(120 * scale)}|{round(230 * scale)}|{round(390 * scale)}|{round(600 * scale)}:0.6|0.5|0.4|0.3"
"#;

    #[test]
    fn parses_a_package_manifest() {
        let p = parse_effect_toml(VINYL).unwrap();
        assert_eq!(p.id, "concat.vinyl");
        assert_eq!(p.name, "Vinyl");
        assert_eq!(p.kind, PackageKind::Audio);
        assert_eq!(p.category, "Tone");
        assert_eq!(p.order, 24);
        assert_eq!(p.intensity.as_deref(), Some("warmth"));
        assert_eq!(p.aliases, vec!["record", "gramophone"]);
        assert_eq!(p.params.len(), 1);
        assert_eq!(p.params[0].key, "warmth");
        assert_eq!(p.params[0].default, 5.0);
        assert_eq!(p.params[0].max, Some(10.0));
        assert_eq!(p.params[0].step, Some(0.5));
        assert!(p.ffmpeg.is_some());
    }

    #[test]
    fn compiles_the_chain_with_defaults() {
        let p = parse_effect_toml(VINYL).unwrap();
        let fragment = p.ffmpeg_fragment(&BTreeMap::new(), 0).unwrap().unwrap();
        // default warmth = 5 → fixed(2 + 5 * 0.4, 2) = 4.00
        assert_eq!(
            fragment,
            "highpass=f=250,lowpass=f=5000,equalizer=f=1200:t=q:w=1.5:g=4.00,alimiter=limit=0.95"
        );
    }

    #[test]
    fn compiles_the_chain_with_applied_values() {
        let p = parse_effect_toml(VINYL).unwrap();
        let mut set = BTreeMap::new();
        set.insert("warmth".to_string(), 10.0);
        let fragment = p.ffmpeg_fragment(&set, 0).unwrap().unwrap();
        assert!(fragment.contains("g=6.00"), "{fragment}");
    }

    #[test]
    fn lets_are_evaluated_before_the_chain() {
        let p = parse_effect_toml(CATHEDRAL).unwrap();
        // size = 55 → scale = 0.5 + 0.55 * 1.5 = 1.325 → 120 * 1.325 = 159
        let fragment = p.ffmpeg_fragment(&BTreeMap::new(), 0).unwrap().unwrap();
        assert!(
            fragment.starts_with("aecho=0.8:0.9:159|"),
            "{fragment}"
        );
    }

    #[test]
    fn a_package_without_a_backend_has_no_fragment() {
        let toml = r#"
[effect]
id = "concat.adjust"
name = "Adjust"
kind = "filter"
category = "Adjust"
"#;
        let p = parse_effect_toml(toml).unwrap();
        assert!(p.ffmpeg.is_none());
        assert!(p.ffmpeg_fragment(&BTreeMap::new(), 0).unwrap().is_none());
        assert!(p.kind.is_video());
        assert!(!p.kind.is_audio());
        assert!(PackageKind::Audio.is_audio());
        assert!(!PackageKind::Audio.is_video());
    }

    #[test]
    fn multi_line_arrays_parse() {
        let p = parse_effect_toml(CATHEDRAL).unwrap();
        assert_eq!(p.ffmpeg.unwrap().lets.len(), 1);
    }

    #[test]
    fn comments_are_dropped() {
        let toml = r##"format = 2 # the version
[effect]
id = "a.b" # the id
"##;
        let p = parse_effect_toml(toml).unwrap();
        assert_eq!(p.id, "a.b");
        assert_eq!(p.format, 2);
    }

    #[test]
    fn missing_id_is_an_error() {
        assert!(parse_effect_toml(r##"[effect]
name = "x"
"##).is_err());
    }

    #[test]
    fn catalogue_loads_package_folders() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("concat.vinyl");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join("effect.toml"), VINYL).unwrap();
        let catalogue = EffectCatalogue::load_dir(dir.path());
        assert!(catalogue.warnings.is_empty(), "{:?}", catalogue.warnings);
        assert!(catalogue.get("concat.vinyl").is_some());
        // Aliases answer too.
        assert!(catalogue.get("record").is_some());
    }

    #[test]
    fn a_broken_package_is_a_warning_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("broken");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join("effect.toml"), "[effect]\nname = \"x\"\n").unwrap();
        let catalogue = EffectCatalogue::load_dir(dir.path());
        assert_eq!(catalogue.warnings.len(), 1);
        assert!(catalogue.get("broken").is_none());
    }

    #[test]
    fn builtin_packages_are_the_audio_ones_plus_our_own() {
        let catalogue = EffectCatalogue::builtin();
        assert!(catalogue.warnings.is_empty(), "{:?}", catalogue.warnings);
        // Concat's audio packages plus our own visual ones.
        // (Aliases share the package, so count the ids, not the entries.)
        let ids: std::collections::BTreeSet<String> =
            catalogue.packages().map(|p| p.id.clone()).collect();
        assert_eq!(
            ids.len(),
            43,
            "25 Concat audio + 12 nexus visual + 6 Concat WGSL"
        );
        let vinyl = catalogue.get("concat.vinyl").expect("vinyl");
        assert_eq!(vinyl.kind, PackageKind::Audio);
        assert!(vinyl.ffmpeg.is_some());
        // Every built-in has a backend: an ffmpeg chain, or a shader the
        // WGSL host carries.
        for package in catalogue.packages() {
            assert!(
                package.ffmpeg.is_some() || package.wgsl.is_some(),
                "{} has no backend",
                package.id
            );
        }
        // Every audio package renders with ffmpeg alone.
        for package in catalogue.packages().filter(|p| p.kind.is_audio()) {
            assert!(package.ffmpeg.is_some(), "{} has no chain", package.id);
        }
        // The WGSL packages carry their shader beside the manifest.
        let vignette = catalogue.get("concat.vignette").expect("vignette");
        let shader = vignette.wgsl.as_ref().expect("the package has a shader");
        assert_eq!(shader.entry, "effect.wgsl");
        assert!(
            shader.body.contains("fn effect(uv: vec2<f32>)"),
            "the shader body was not read in"
        );
    }

    /// The frame size the export hands to a chain.
    fn frame_env() -> BTreeMap<String, f64> {
        let mut env = BTreeMap::new();
        env.insert("width".to_string(), 1280.0);
        env.insert("height".to_string(), 720.0);
        env
    }

    #[test]
    fn our_visual_packages_carry_an_ffmpeg_chain() {
        let catalogue = EffectCatalogue::builtin();
        for id in [
            "nexus.adjust",
            "nexus.blur",
            "nexus.chroma-shift",
            "nexus.cutout",
            "nexus.grayscale",
            "nexus.grain",
            "nexus.ink",
            "nexus.pixelate",
            "nexus.sepia",
            "nexus.sharpen",
            "nexus.temperature",
            "nexus.vignette",
        ] {
            let package = catalogue.get(id).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(package.kind, PackageKind::Effect, "{id}");
            assert!(package.kind.is_video(), "{id}");
            assert!(!package.kind.is_audio(), "{id}");
            let fragment = package
                .ffmpeg_fragment_with_env(&BTreeMap::new(), 0, &frame_env())
                .unwrap()
                .unwrap_or_else(|| panic!("{id} has no chain"));
            assert!(!fragment.is_empty(), "{id}");
            assert!(!fragment.contains('{'), "{id} has an open slot: {fragment}");
        }
    }

    #[test]
    fn our_packages_render_their_defaults() {
        let catalogue = EffectCatalogue::builtin();
        let fragment = |id: &str| {
            catalogue
                .get(id)
                .unwrap()
                .ffmpeg_fragment(&BTreeMap::new(), 0)
                .unwrap()
                .unwrap()
        };
        assert_eq!(
            fragment("nexus.adjust"),
            "eq=brightness=0.000:contrast=1.000:saturation=1.000:gamma=1.000"
        );
        assert_eq!(fragment("nexus.blur"), "gblur=sigma=8.00:steps=1");
        assert_eq!(
            fragment("nexus.sharpen"),
            "unsharp=luma_amount=1.50:luma_msize_x=5:luma_msize_y=5"
        );
        assert_eq!(fragment("nexus.grayscale"), "hue=s=0.000");
        assert_eq!(
            fragment("nexus.temperature"),
            "colortemperature=temperature=6500"
        );
        assert_eq!(fragment("nexus.cutout"), "colorkey=0x00FF00:0.300:0.100");
        assert_eq!(fragment("nexus.grain"), "noise=alls=20:allf=t+u");
        assert_eq!(
            fragment("nexus.ink"),
            "edgedetect=low=0.150:high=0.500:mode=1"
        );
        assert_eq!(fragment("nexus.vignette"), "vignette=angle=PI/27.00");
        assert_eq!(fragment("nexus.chroma-shift"), "rgbashift=rh=1.000:bh=-1.000");
        assert_eq!(
            fragment("nexus.sepia"),
            "colorchannelmixer=0.393:0.769:0.189:0:0.349:0.686:0.168:0:0.272:0.534:0.131:0:0:0:0"
        );
    }

    #[test]
    fn a_size_aware_package_reads_the_frame_size() {
        let catalogue = EffectCatalogue::builtin();
        let package = catalogue.get("nexus.pixelate").unwrap();
        let fragment = package
            .ffmpeg_fragment_with_env(&BTreeMap::new(), 0, &frame_env())
            .unwrap()
            .unwrap();
        assert_eq!(
            fragment,
            "scale=trunc(iw/10)*10:trunc(ih/10)*10:flags=neighbor,scale=1280:720:flags=neighbor"
        );
        // Without the frame size the chain cannot be built — and it says
        // so instead of emitting a broken filter.
        assert!(
            package.ffmpeg_fragment(&BTreeMap::new(), 0).is_err(),
            "the chain needs the frame size"
        );
    }

    #[test]
    fn a_param_value_moves_the_chain() {
        let catalogue = EffectCatalogue::builtin();
        let package = catalogue.get("nexus.blur").unwrap();
        let mut set = BTreeMap::new();
        set.insert("sigma".to_string(), 12.5);
        let fragment = package.ffmpeg_fragment(&set, 0).unwrap().unwrap();
        assert_eq!(fragment, "gblur=sigma=12.50:steps=1");
    }

    #[test]
    fn a_project_package_wins_over_a_builtin() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("concat.vinyl");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("effect.toml"),
            "[effect]\nid = \"concat.vinyl\"\nkind = \"audio\"\n\n[ffmpeg]\nchain = \"volume=0.5\"\n",
        )
        .unwrap();
        let catalogue = EffectCatalogue::for_project(dir.path());
        let fragment = catalogue
            .get("concat.vinyl")
            .unwrap()
            .ffmpeg_fragment(&BTreeMap::new(), 0)
            .unwrap()
            .unwrap();
        assert_eq!(fragment, "volume=0.5", "the project's package wins");
    }
}
