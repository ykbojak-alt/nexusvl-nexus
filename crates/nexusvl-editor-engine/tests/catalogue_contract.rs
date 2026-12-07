//! The desktop catalogue and the engine must agree on which packages
//! render.
//!
//! The UI badges a package "Live" from the catalogue record (`renders`).
//! The engine renders it from the ffmpeg chain in its own manifest. If the
//! two drift apart, the UI promises an effect the engine cannot draw —
//! the exact failure W-074-P4-B had to fix for the visual packages.
//!
//! Run with: cargo test -p nexusvl-editor-engine --test catalogue_contract

use nexusvl_editor_engine::effects::EffectCatalogue;
use serde_json::Value;
use std::path::PathBuf;

/// The desktop catalogue (the UI reads it as JSON).
fn desktop_catalogue() -> Vec<Value> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/desktop/src/assets/effects/catalogue.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

/// Whether the catalogue record claims the package renders.
fn claims_live(entry: &Value) -> bool {
    entry
        .get("renders")
        .and_then(|v| v.as_bool())
        .unwrap_or_else(|| entry["kind"].as_str() == Some("audio"))
}

#[test]
fn the_desktop_catalogue_and_the_engine_agree_on_what_renders() {
    let raw = desktop_catalogue();
    let engine = EffectCatalogue::builtin();
    assert!(engine.warnings.is_empty(), "{:?}", engine.warnings);

    let mut live = 0usize;
    for entry in &raw {
        let id = entry["id"].as_str().expect("every catalogue entry has an id");
        let renders = claims_live(entry);
        match engine.get(id) {
            Some(package) => {
                let backend = package.ffmpeg.is_some();
                assert_eq!(
                    renders, backend,
                    "{id}: the catalogue says renders={renders}, the engine says backend={backend}"
                );
                if renders {
                    live += 1;
                }
            }
            None => {
                assert!(
                    !renders,
                    "{id} is badged Live, but the engine has no such package"
                );
            }
        }
    }

    // 25 Concat audio packages + 12 of ours.
    assert_eq!(live, 37, "the packages that really render");

    // Every package the engine ships is in the catalogue, and badged
    // after what it can really do: a package with an ffmpeg chain renders
    // (Live), a package with only a WGSL shader does not draw yet (Soon).
    for package in engine.packages() {
        // Aliases are plain words; canonical ids are author.name.
        if !package.id.contains('.') {
            continue;
        }
        let entry = raw
            .iter()
            .find(|e| e["id"].as_str() == Some(package.id.as_str()))
            .unwrap_or_else(|| {
                panic!(
                    "{} ships with the engine but is missing from the desktop catalogue",
                    package.id
                )
            });
        if package.ffmpeg.is_some() {
            assert!(
                claims_live(entry),
                "{} ships with an ffmpeg chain but is not badged Live",
                package.id
            );
        } else {
            assert!(
                !claims_live(entry),
                "{} has no ffmpeg chain yet but is badged Live",
                package.id
            );
        }
    }
}

#[test]
fn our_visual_packages_are_in_the_desktop_catalogue() {
    let raw = desktop_catalogue();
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
        let entry = raw
            .iter()
            .find(|e| e["id"].as_str() == Some(id))
            .unwrap_or_else(|| panic!("{id} is missing from the desktop catalogue"));
        assert!(claims_live(entry), "{id} must be badged Live");
        assert_eq!(entry["kind"].as_str(), Some("effect"), "{id}");
        assert!(
            entry["params"].as_array().map(|p| !p.is_empty()).unwrap_or(false),
            "{id} must carry its parameters"
        );
    }
}

#[test]
fn concat_visual_packages_stay_soon() {
    // The WGSL packages of Concat have no ffmpeg backend — they must not
    // be badged Live.
    let raw = desktop_catalogue();
    for id in ["concat.adjust", "concat.vinyl", "concat.bright"] {
        let entry = raw
            .iter()
            .find(|e| e["id"].as_str() == Some(id))
            .unwrap_or_else(|| panic!("{id} is missing from the desktop catalogue"));
        if id == "concat.vinyl" || id == "concat.bright" {
            // Audio packages of Concat do render.
            assert!(claims_live(entry), "{id} is an audio package and renders");
        } else {
            assert!(!claims_live(entry), "{id} is a WGSL package and must stay Soon");
        }
    }
}
