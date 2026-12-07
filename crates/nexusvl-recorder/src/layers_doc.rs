//! `layers.json` v2 document helpers (W-073-P2a groundwork).
//!
//! Concat's document model (`D:\research\concat-spec\11-doc-model.md`)
//! stores a document as a list of sequences; NexusVL's `layers.json`
//! historically was a flat `{"version":1,"layers":[…],"markers":[…]}`
//! document — effectively a single-sequence document.
//!
//! v2 shape (written by [`ProjectStore::save_layers`]):
//!
//! ```json
//! {
//!   "version": 2,
//!   "activeSequence": 0,
//!   "sequences": [{"id": "seq_1", "name": "Sequence 1",
//!                  "layers": […], "markers": […]}],
//!   "layers": […],   // mirror of sequences[activeSequence].layers
//!   "markers": […],  // mirror of sequences[activeSequence].markers
//!   "textClipStyles": {…}
//! }
//!
//! Phase A keeps every existing writer working on the top-level
//! `layers`/`markers` mirror: [`migrate_on_load`] refreshes the mirror
//! from the canonical `sequences` on read, and [`prepare_for_save`]
//! wraps legacy docs and copies the mirror back into the active
//! sequence on write. Non-active sequences are preserved untouched.
//! When the editor grows real multi-sequence UI (P2b+), writers will
//! target `sequences[i]` directly and the mirror stays for old readers.

use serde_json::{json, Value};

/// `layers.json` schema version written by v2-aware saves.
pub const LAYERS_DOC_VERSION: u32 = 2;

/// Id/name stamped on a sequence migrated from a legacy flat document.
const MIGRATED_SEQ_ID: &str = "seq_1";
const MIGRATED_SEQ_NAME: &str = "Sequence 1";

fn as_array_mut<'a>(doc: &'a mut Value, key: &str) -> Option<&'a mut Vec<Value>> {
    doc.get_mut(key)?.as_array_mut()
}

fn sequences(doc: &Value) -> Option<&Vec<Value>> {
    doc.get("sequences")?.as_array()
}

/// `true` when the document carries a non-empty `sequences` array.
pub fn has_sequences(doc: &Value) -> bool {
    sequences(doc).map(|s| !s.is_empty()).unwrap_or(false)
}

/// Clamp `activeSequence` into the valid range, writing the field back.
/// Missing/invalid → 0.
fn clamp_active(doc: &mut Value) {
    let len = sequences(doc).map(|s| s.len()).unwrap_or(0);
    let active = doc
        .get("activeSequence")
        .and_then(Value::as_u64)
        .map(|a| a as usize)
        .filter(|a| *a < len)
        .unwrap_or(0);
    doc["activeSequence"] = json!(active);
}

/// Wrap the flat top-level `layers`/`markers` into `sequences[0]`
/// (legacy v1 doc → v2). No-op when sequences already exist.
fn wrap_legacy(doc: &mut Value) {
    if has_sequences(doc) {
        return;
    }
    let layers = doc.get("layers").cloned().unwrap_or_else(|| json!([]));
    let markers = doc.get("markers").cloned().unwrap_or_else(|| json!([]));
    doc["sequences"] = json!([{
        "id": MIGRATED_SEQ_ID,
        "name": MIGRATED_SEQ_NAME,
        "layers": layers,
        "markers": markers,
    }]);
    doc["activeSequence"] = json!(0);
    doc["version"] = json!(LAYERS_DOC_VERSION);
}

/// In-memory migration for LOAD paths (`load_layers`, `update_layers`).
///
/// - Legacy doc (no `sequences`): wrapped into `sequences[0]`; the
///   top-level `layers`/`markers` already are that sequence's content,
///   so they stay as the mirror.
/// - v2 doc: `sequences` is canonical — the top-level mirror is
///   refreshed FROM `sequences[activeSequence]` so legacy readers
///   (and Phase-A writers about to mutate the mirror) see the active
///   sequence's real content.
pub fn migrate_on_load(doc: &mut Value) {
    if !has_sequences(doc) {
        wrap_legacy(doc);
        return;
    }
    clamp_active(doc);
    let active = doc["activeSequence"].as_u64().unwrap_or(0) as usize;
    let seq = doc["sequences"][active].clone();
    doc["layers"] = seq.get("layers").cloned().unwrap_or_else(|| json!([]));
    doc["markers"] = seq.get("markers").cloned().unwrap_or_else(|| json!([]));
    doc["version"] = json!(LAYERS_DOC_VERSION);
}

/// Normalize before SERIALIZING (`save_layers`).
///
/// - Legacy doc → same wrap as [`migrate_on_load`] (top-level becomes
///   `sequences[0]`).
/// - v2 doc → the top-level `layers`/`markers` mirror (what every
///   Phase-A writer just edited) is copied INTO
///   `sequences[activeSequence]`; other sequences are preserved as
///   loaded. `activeSequence` is clamped into range.
pub fn prepare_for_save(doc: &mut Value) {
    wrap_legacy(doc);
    clamp_active(doc);
    let active = doc["activeSequence"].as_u64().unwrap_or(0) as usize;
    let layers = doc.get("layers").cloned().unwrap_or_else(|| json!([]));
    let markers = doc.get("markers").cloned().unwrap_or_else(|| json!([]));
    if let Some(seq) = as_array_mut(doc, "sequences")
        .and_then(|s| s.get_mut(active))
        .and_then(Value::as_object_mut)
    {
        seq.insert("layers".into(), layers);
        seq.insert("markers".into(), markers);
    }
    doc["version"] = json!(LAYERS_DOC_VERSION);
}

/// Fresh empty v2 document — used when `layers.json` is absent.
pub fn empty_doc() -> Value {
    json!({
        "version": LAYERS_DOC_VERSION,
        "activeSequence": 0,
        "sequences": [{
            "id": MIGRATED_SEQ_ID,
            "name": MIGRATED_SEQ_NAME,
            "layers": [],
            "markers": [],
        }],
        "layers": [],
        "markers": [],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_doc_wraps_into_sequence_zero() {
        let mut doc = json!({
            "version": 1,
            "layers": [{"id": "l1", "kind": "video", "clips": []}],
            "markers": [{"id": "m1", "atMs": 5}],
            "textClipStyles": {"cap": {"fontSize": 48}},
        });
        migrate_on_load(&mut doc);
        assert!(has_sequences(&doc));
        assert_eq!(doc["version"], 2);
        assert_eq!(doc["activeSequence"], 0);
        let seq = &doc["sequences"][0];
        assert_eq!(seq["id"], "seq_1");
        assert_eq!(seq["layers"], doc["layers"]);
        assert_eq!(seq["markers"], doc["markers"]);
        // Aux keys untouched.
        assert!(doc.get("textClipStyles").is_some());
    }

    #[test]
    fn v2_doc_mirror_comes_from_active_sequence() {
        let mut doc = json!({
            "version": 2,
            "activeSequence": 1,
            "sequences": [
                {"id": "a", "name": "A", "layers": [{"id": "la"}], "markers": []},
                {"id": "b", "name": "B", "layers": [{"id": "lb"}], "markers": [{"id": "mb"}]},
            ],
            // Stale mirror — must be overwritten from seq[1] on load.
            "layers": [{"id": "stale"}],
            "markers": [],
        });
        migrate_on_load(&mut doc);
        assert_eq!(doc["layers"], json!([{"id": "lb"}]));
        assert_eq!(doc["markers"], json!([{"id": "mb"}]));
    }

    #[test]
    fn save_syncs_mirror_into_active_sequence_only() {
        let mut doc = empty_doc();
        // Simulate a second sequence existing already.
        doc["sequences"].as_array_mut().unwrap().push(json!({
            "id": "seq_2", "name": "S2",
            "layers": [{"id": "keep"}], "markers": [],
        }));
        migrate_on_load(&mut doc);
        // Phase-A writer mutates the top-level mirror.
        doc["layers"] = json!([{"id": "new"}]);
        doc["markers"] = json!([{"id": "mk"}]);
        prepare_for_save(&mut doc);
        let seqs = doc["sequences"].as_array().unwrap();
        assert_eq!(seqs[0]["layers"], json!([{"id": "new"}]));
        assert_eq!(seqs[0]["markers"], json!([{"id": "mk"}]));
        // Non-active sequence untouched.
        assert_eq!(seqs[1]["layers"], json!([{"id": "keep"}]));
        assert_eq!(doc["layers"], json!([{"id": "new"}]));
    }

    #[test]
    fn out_of_range_active_clamps_to_zero() {
        let mut doc = json!({
            "version": 2, "activeSequence": 9,
            "sequences": [{"id": "a", "layers": [], "markers": []}],
            "layers": [], "markers": [],
        });
        migrate_on_load(&mut doc);
        assert_eq!(doc["activeSequence"], 0);
    }

    #[test]
    fn empty_doc_is_valid_v2() {
        let doc = empty_doc();
        assert!(has_sequences(&doc));
        assert_eq!(doc["version"], 2);
        migrate_on_load(&mut doc.clone());
    }
}
