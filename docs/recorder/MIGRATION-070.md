# MIGRATION-070 — schema-version matrix (engine side, W-070 risk R5)

Inventory of every versioned artifact the editor engine reads/writes,
its compat behavior, and the fixture test that pins it. Verified against
HEAD `33b6677`+ (lib 267/267 green).

## Version inventory

| artifact | version field | current | read behavior | write behavior |
|---|---|---|---|---|
| `project.json` (recorder `Project`) | `schemaVersion` | `PROJECT_SCHEMA_VERSION = 1` | **hard gate** — `load_project` rejects `!= 1` (`contract.rs:62`) | recorder writes 1 |
| `layers.json` | `version` | `1` (informational) | **ignored** — `LayersDoc.version` is `#[allow(dead_code)]`; serde `default` on every field → absent/legacy/unknown all parse | `recorder_project_layers_save` writes `{"version":1,"layers":[...],"textClipStyles":{...},"markers":[...]}` |
| `captions.json` (`CaptionDocument`) | `version` | `CAPTION_DOC_VERSION = 1` | parsed, value not gated; `#[serde(default)]` struct → sparse docs OK | captions import writes 1 |
| render document (`RenderDocument`) | `schemaVersion` | `RENDER_SCHEMA_VERSION = 2`, `MIN_SUPPORTED = 1` | `validate()` accepts **1..=2**; v1 fields absent → serde defaults (`layers:[]`, `textClipStyles:{}`, `markers:[]`) = read-shim by construction | `build_render_document` writes 2 |
| `annotations.json` | `version` | `ANNOTATION_DOC_VERSION` | same tolerant pattern | recorder writes current |

## Compat rules (what "migration" means here)

1. **project.json** — the ONLY hard version gate. A future bump requires
   an explicit migration step (comment at `project.rs:25`); today there
   is exactly one accepted value.
2. **layers.json** — de-facto unversioned: `version` is written for
   humans/future use but never checked. Compat comes from serde:
   - missing `version`/`textClipStyles`/`markers` → defaults (empty);
   - missing clip/layer optional fields → per-field `#[serde(default)]`
     (speed=1.0, muted=false, fades=0, transitions/text=None,
     enabled=true, opacity=1.0);
   - **unknown fields at doc/layer/clip/marker/source level are ignored**
     — forward-compat: a newer writer's extra keys never break an older
     reader (no `deny_unknown_fields` anywhere in the chain);
   - corrupt JSON → `layers_error` warning, project still resolves
     (never fatal — `corrupt_layers_json_warns_not_fails`).
3. **RenderDocument v1→v2** — schemaVersion 1 input validates; absent
   v2 collections deserialize empty → bit-identical v1 render behavior.
   `schema_version_bounds_enforced` pins 1 ok / 2 ok / 3+0 rejected.
4. **Frontend `normalizeLayers`** (`tracks.ts`) is a UI-side display
   normalizer only — the engine has no normalize step; serde defaults
   ARE the engine shim.

## document_rev stability (Q3 answer)

`RenderDocument::revision()` hashes `"tracks": self.tracks` **whole** —
so `layers`, `textClipStyles`, and `markers` all participate:

| diff | bumps rev? | correct? |
|---|---|---|
| markers add/remove/rename | **YES** | YES — markers → MP4/MOV chapters (output metadata) |
| textClipStyles value change | **YES** | YES — styles change rendered text pixels |
| encode params (crf/encoderPreset/quality/…) | NO | YES — excluded by design (E0 §E0.6) |
| export.fps/resolution | YES | YES — effective canvas override |

So markers/textClipStyles-only diffs DO change `document_rev` — that is
correct, not a violation: both affect output. (A hypothetical
"rev-stable aux field" would have to live outside `tracks` — none exists
today.) Pinned by `layers_json_aux_keys_preserved_and_rev_sensitive` +
`markers_json_flows_into_render_document`.

## Fixture-test matrix

| scenario | test | asserts |
|---|---|---|
| legacy v1 layers.json (no version/aux) | `layers_json_legacy_v1_loads_with_defaults` | loads, all defaults, validates |
| sparse clip (missing optionals) | `layers_json_missing_optional_fields_default` | srcInMs/timelineStart/speed/enabled/opacity defaults |
| unknown fields everywhere | `layers_json_unknown_fields_forward_compat` | doc/layer/clip/marker/source extras ignored, `version:2` tolerated |
| aux keys preserved + rev | `layers_json_aux_keys_preserved_and_rev_sensitive` | textClipStyles→`tracks.text_clip_styles`, markers→`tracks.markers`, both bump rev |
| layers flow + clip fingerprint | `layers_json_flows_into_render_document` | file rename bumps rev |
| markers flow + rev | `markers_json_flows_into_render_document` | chapters-affecting → rev bump |
| corrupt layers.json | `corrupt_layers_json_warns_not_fails` | warning not fatal |
| bad project schemaVersion | `bad_schema_version_fails_load` | hard reject |
| render doc v1 shim | `schema_version_bounds_enforced` (document.rs) | 1/2 ok, 0/3 rejected |
| encode params excluded | `document_rev_stable_and_sensitive` (document.rs) | crf/preset no bump; fps/resolution bump |

## Gaps / notes for ARCH

- `layers.json version` is decorative — if a real v2 layers schema ever
  lands, the gate must be added THEN (today: no migration needed, serde
  defaults cover it).
- `captions.json version` likewise ungated.
- project.json is the single hard gate — any 0.7.x project bump needs a
  read-shim or migration BEFORE writers emit it.
