# ARCH W-REC-R4-DESIGN — Timeline/annotations live, project schema v1, editor MVP scope (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Код не изменялся. Опирается на R1-R3 (`ARCH-wrecr1design.md`, `ARCH-wrecr2design.md`, `ARCH-wrecr3design.md`), Capptivo reference `D:\Temp\capptivo-recon @2ad85b0`, и текущий NexusVL `crates/nexusvl-recorder/src/annotations.rs`.

## 0. Scope / FORGE cut

R4 покрывает:
1. **Timeline/annotations live** — аннотации во время записи и базовая timeline-модель.
2. **Project format `schemaVersion=1` + atomic store** — on-disk layout, manifest, atomic writes, migration seam.
3. **Editor parity MVP-scope** — практичный MVP без полного wgpu engine.

**FORGE cut (принятый):** для аннотаций/рендера MVP использовать **ASS-overlay burn-in через ffmpeg/libass** (`subtitles`/`ass` filter path), **без полного wgpu engine**. Полный wgpu compositor/editor engine — отдельный эпик (0.6+/later).

## 1. Project format `schemaVersion=1`

### 1.1 Directory layout

One directory per recording under NexusVL app data (or configured recordings root):

```text
<recordings_root>/projects/<project_id>/
  project.json          # manifest, schemaVersion=1
  meta.json             # capture/encode stats, offsets
  screen.mp4            # canonical screen recording (fragmented during record, finalized)
  camera.mp4            # optional canonical camera (normalized)
  cursor.json           # optional cursor track
  annotations.json       # optional timed annotations (MVP canonical)
  annotations.ass       # optional generated export artifact/cache
  thumbnail.jpg         # optional
  editor_state.json     # optional if split out; or embedded in project.json
  tmp/                  # transient staging files (optional)
```

NexusVL migration note: existing simple recordings imported as files can get a lazy project wrapper; no forced migration for old library items.

### 1.2 `project.json` (schemaVersion=1)

```json
{
  "schemaVersion": 1,
  "id": "rec_01...",
  "title": "Recording 2026-12-01 12:00",
  "createdAt": "2026-12-01T12:00:00Z",
  "updatedAt": "2026-12-01T12:05:00Z",
  "source": {
    "kind": "display|window|area|device",
    "sourceId": "display:1",
    "sourceTitle": "Built-in Display",
    "crop": null
  },
  "capture": {
    "fps": 30,
    "width": 1920,
    "height": 1080,
    "scaleFactor": 2.0,
    "capturedSystemAudio": true,
    "capturedMicrophone": false,
    "capturedCamera": false,
    "tracksCursor": true
  },
  "files": {
    "screen": "screen.mp4",
    "camera": "camera.mp4",
    "cursor": "cursor.json",
    "annotations": "annotations.json",
    "meta": "meta.json",
    "thumbnail": "thumbnail.jpg"
  },
  "timeline": {
    "durationMs": 12345,
    "segments": [
      { "id": "seg1", "startMs": 0, "endMs": 12345, "enabled": true }
    ]
  },
  "editorState": {
    "version": 1,
    "playheadMs": 0,
    "zoom": 1.0,
    "annotationsVisible": true
  }
}
```

Design rules:
- `schemaVersion` integer, always present. Bump only with explicit migration.
- `editorState` may be opaque JSON for forward flexibility, but MVP should keep known fields typed where cheap.
- `files` are relative names inside project dir; never absolute paths in manifest.
- `meta.json` carries volatile capture stats; `project.json` carries user-editable manifest.

### 1.3 `meta.json`

```json
{
  "width": 1920,
  "height": 1080,
  "fps": 30,
  "durationSeconds": 12.345,
  "framesEncoded": 370,
  "framesDropped": 0,
  "scaleFactor": 2.0,
  "cameraOffsetMs": 120,
  "audio": { "system": true, "mic": false, "sampleRate": 48000, "channels": 2 },
  "encoder": { "name": "libx264", "hwFallback": null }
}
```

### 1.4 `annotations.json` (MVP)

Reuse/extend NexusVL `nexusvl-recorder` annotation shape where possible:

```json
{
  "version": 1,
  "items": [
    {
      "id": "ann_01",
      "kind": "text|box|highlight|arrow", 
      "startMs": 1000,
      "endMs": 2500,
      "x": 0.1, "y": 0.1, "w": 0.2, "h": 0.08,
      "text": "Click here",
      "color": "#FFD400",
      "opacity": 1.0,
      "strokePx": 4,
      "fontSizePx": 32,
      "filled": false
    }
  ]
}
```

MVP kinds: `text`, `box` (outline/filled). `arrow/highlight/freehand` can be R4.1+; if stored, editor may display but export can degrade with warning. Normalized coords (0..1) preferred over pixel coords for resolution independence; import path can convert legacy pixel annotations.

## 2. Atomic store

### 2.1 Reference

Capptivo `project/store.rs`: atomic write (`write .tmp`, fsync, rename), `manifest_write: Mutex<()>` serializing read-modify-write on `project.json`; `update_project` is single chokepoint. `finalize` preserves editor_state/title/created_at.

### 2.2 Proposed NexusVL store API

```rust
pub struct ProjectStore {
    root: PathBuf,
    manifest_write: Mutex<()>,
}

impl ProjectStore {
    pub fn create(&self) -> Result<(ProjectId, PathBuf), RecorderError>;
    pub fn load(&self, id: &ProjectId) -> Result<Project, RecorderError>;
    pub fn project_dir(&self, id: &ProjectId) -> Result<PathBuf, RecorderError>;
    pub fn write_recording_stub(&self, id: &ProjectId, cfg: &RecorderConfig) -> Result<(), RecorderError>;
    pub fn finalize_recording(&self, id: &ProjectId, cfg: &RecorderConfig, art: &RecordingArtifacts) -> Result<Project, RecorderError>;

    pub fn update_project(&self, id: &ProjectId, mutate: impl FnOnce(&mut Project)) -> Result<Project, RecorderError>;
    pub fn save_editor_state(&self, id: &ProjectId, state: EditorState) -> Result<(), RecorderError>;
    pub fn save_annotations(&self, id: &ProjectId, doc: AnnotationDocument) -> Result<(), RecorderError>;
    pub fn load_annotations(&self, id: &ProjectId) -> Result<AnnotationDocument, RecorderError>;
}
```

### 2.3 Atomic write rules

- All JSON writes: serialize -> write `<name>.tmp.<pid>` in same dir -> fsync file -> rename to target -> fsync dir (best effort on Windows where dir fsync semantics differ).
- Never write directly over target. Never use fixed `project.tmp` shared across concurrent writers.
- `manifest_write` lock held for full load-mutate-write of `project.json`.
- `finalize_recording` must preserve user-edited fields (`title`, `editorState`, `timeline.segments` edits, annotations) if editor touched manifest during recording/finalize race. Follow Capptivo's merge pattern.
- Project id validation: strict charset `[A-Za-z0-9_-]`, no path separators/dots traversal. All path joins go through `dir_for()`.

### 2.4 Migration seam

```rust
pub const SCHEMA_VERSION: u32 = 1;

fn migrate(value: &mut serde_json::Value) -> Result<(), RecorderError> {
    let v = value.get("schemaVersion").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    match v {
        0 => migrate_v0_to_v1(value)?,
        1 => {}
        n if n > SCHEMA_VERSION => return Err(RecorderError::UnsupportedSchema(n)),
        _ => {}
    }
    value["schemaVersion"] = json!(SCHEMA_VERSION);
    Ok(())
}
```

v0 can represent legacy NexusVL annotation files or old Capptivo-shaped manifests imported during migration tooling.

## 3. Timeline/annotations live

### 3.1 Live capture model

Two layers:

- **Recording-time live annotations**: quick marks made while recording (text/box/arrow) over overlay. Stored as `annotations.json` with timestamps relative to recording epoch/timeline t=0.
- **Editor-time annotations**: same data model, editable after record.

Use the same `AnnotationDocument` schema for both. No separate incompatible format.

### 3.2 Live overlay

- Overlay window/webview receives annotation tool events (draw box, place text, select color). It renders locally for immediate feedback.
- On create/update/delete, desktop command persists via atomic store (`save_annotations`) or appends to in-memory doc and checkpoints periodically (e.g. 2s debounce + on stop). Checkpoint on stop is mandatory.
- Recording timestamps: annotation `startMs/endMs` are in capture timeline ms (same clock domain as screen). For live recording, "now" comes from controller elapsed/epoch.

### 3.3 Timeline model (MVP)

```rust
pub struct TimelineSegment { pub id: String, pub start_ms: i64, pub end_ms: i64, pub enabled: bool }
pub struct Timeline { pub duration_ms: i64, pub segments: Vec<TimelineSegment> }
```

MVP operations: trim start/end, split/cut segment, enable/disable segment. No multi-track NLE. Playback/export resolves effective timeline by concatenating enabled segments.

### 3.4 Live state sync

- `RecorderEvent::Elapsed` drives playhead/time UI.
- Annotation edits emit `recorder://annotations-changed` or are polled on save; avoid high-frequency IPC on every mouse move (batch on pointer up).
- During active recording, project manifest may be stub; annotations can live in `annotations.json` before final project finalize.

## 4. Editor parity MVP-scope (no full wgpu engine)

### 4.1 MVP features

- Open recording project (screen + optional camera/cursor/annotations).
- Playback with timeline, playhead, seek, trim/cut segments.
- Annotation list: add/edit/delete text/box, timing, color, position/size.
- Simple cursor overlay preview (DOM/canvas in editor UI) — not baked into video during live preview.
- Export MP4: apply trim/cut segments and burn annotations using **ASS overlay** via ffmpeg.

### 4.2 ASS-overlay export path (FORGE cut)

Instead of wgpu compositor, generate `.ass` from `annotations.json` and burn with ffmpeg:

```text
ffmpeg -y -i screen.mp4 -vf "ass=annotations.ass" -c:v libx264 -preset veryfast -crf 18 -c:a copy out.mp4
```

With segments/cuts, first build segment filter/select+concat or intermediate trimmed stream, then apply ASS on output timeline. For MVP, simplest: trim by `-ss/-to` for single segment, or `filter_complex trim+concat,setpts` for multiple segments; generate ASS times in exported timeline coordinates.

**ASS mapping:**
- `text` -> Dialogue with `\pos(x,y)`/`\an7`, font size, primary colour.
- `box` -> Dialogue with drawing commands (`\p1`) or vector rectangle; outline/fill via ASS styles.
- Unsupported kinds -> warning, skip.

**Why ASS:** widely supported by ffmpeg/libass, handles timed text/boxes adequately, avoids implementing wgpu text/shape renderer now. Visual parity is "good enough MVP", not pixel-perfect Capptivo engine parity.

### 4.3 Explicit non-goals (separate epic)

- Full wgpu compositor/scene engine (`wgpu/glyphon`), GPU blur/shadows/background layouts.
- Live-FX TS engine and real-time preview composition parity.
- Animated cursor physics identical to Capptivo engine.
- Multi-track advanced NLE, keyframes, masks, transitions.

## 5. Layering on R1-R3

- **R1** provides screen/audio capture, shared epoch, ffmpeg encoder, finalize hook. R4 extends finalize to write `project.json`, `meta.json`, `annotations.json` placeholder, timeline default segment.
- **R2** provides area picker/mic/permissions. R4 records source/crop in project manifest.
- **R3** provides `cursor.json`, camera artifacts, offsets. R4 includes them in `files` and editor preview/export inputs.
- **R4 store** becomes the canonical artifact index for editor open/recent/export.

## 6. Risks / open decisions

1. **ASS fidelity:** box/arrow/highlight parity limited vs future wgpu engine; acceptable for MVP with explicit warning on unsupported kinds.
2. **Coords:** normalize to 0..1 now; migrate legacy pixel annotations.
3. **Segment export complexity:** multi-segment concat + ASS time remap needs careful tests.
4. **Live annotation persistence:** debounce/checkpoint strategy must not lose last mark on crash; checkpoint on stop mandatory.
5. **Manifest/editor_state conflicts:** use `update_project` lock and preserve user fields on finalize.

## Bottom line

- **Project format v1:** `schemaVersion=1`, manifest + meta + artifacts, relative files, atomic temp-fsync-rename writes, `manifest_write` lock, migration seam.
- **Timeline/annotations live:** same annotation schema for live and editor; checkpoints on change/stop; timeline segments MVP (trim/cut/enable).
- **Editor MVP parity:** playback/trim/annotation edit + export via ffmpeg ASS-overlay burn-in. **No full wgpu engine** (separate epic), per FORGE cut.