# WGSL host / track C / batch 2 — project (ARCH, read-only analysis)

Status: **PLAN ONLY**. No code changed, no commit. Source of truth for this plan:
- Concat renderer: `D:\research\Concat` (`v0.2.13`), crates `concat-render` + `concat-core` + `concat-effects`.
- NexusVL target: `D:\nexus\captae-nexus\crates\nexusvl-editor-engine` (this repo).

Batch 1 (already landed, `17270a9`, not re-done here): `src/wgsl/{contract,compile,params}.rs`, 6 copied WGSL assets, `tests/wgsl_host.rs` (11 passed). Missing: GPU execution.

## 1. Concat renderer dissection (exact file:line)

All line refs below are against `D:\research\Concat\src\crates\concat-render\src\gpu.rs` (wgpu 30 style) unless noted.

### 1.1 WGSL contract (matches NexusVL `contract.rs`)
- `gpu.rs:185-200` — WGSL-side structs/bindings embedded in the mask-stack shader (same contract as effect shaders):
  - `struct Frame { @align(16) size: vec2<f32>, time: f32, intensity: f32, clip_time: f32 }`
  - `struct Params { header: vec4<f32>, masks: array<vec4<f32>, 32> }` (mask-stack shape; effect packages use their own `Params` layout)
  - `@group(0) @binding(0) var source: texture_2d<f32>; @binding(1) sampler`
  - `@group(1) @binding(0) var<uniform> frame: Frame; @binding(1) var<uniform> params: Params`
  - entry points `vs_main` (fullscreen triangle, `gpu.rs:208-216`) and `fs_main`.
- `gpu.rs:40` imports `concat_core::shader::{Lut, RevealMap, ShaderPass, TransitionPass}`.
- Contract assumptions already mirrored in NexusVL `contract.rs`: group(0)=source+sampler, group(1)=frame+params uniforms, group(2)=LUT 3D+sampler, group(3)=reveal 2D+sampler.

### 1.2 Bind group layouts (creation)
- `gpu.rs:1781-1796` — **group 1 (uniforms)** `uniform_layout` (`"concat pass uniforms"`): 2 uniform-buffer bindings (`uniform_entry` helper at 1782-1791), `visibility = VERTEX | FRAGMENT`, `min_binding_size = None`.
- `gpu.rs:1798-1817` — **group 2 (LUT)** `lut_layout` (`"concat lut"`): binding 0 = `Texture { sample_type: Float { filterable: true }, view_dimension: D3 }`, binding 1 = filtering `Sampler` (`sampler_entry`, `gpu.rs:1000-1020`).
- `gpu.rs:1819-1844` — **group 3 (reveal)** `reveal_layout` (`"concat pass reveal map"`): binding 0 = `Texture { sample_type: Float { filterable: true }, view_dimension: D2 }` (`R8Unorm` view), binding 1 = filtering `Sampler`. Comment: "Every pass binds one - a map that reveals everything when the package has none..." (`gpu.rs:1819-1822`).
- `gpu.rs:1845-1855` — **transition input layout** `transition_layout`: 2 texture+sampler pairs (from/to), no reveal group.
- Group 0 for effect passes is `bind_layout` (source picture+sampler), selected by `forge/compile` (`gpu.rs:880-891`, `1070+` context): single-input passes use `bind_layout`; multi-stage passes use `pictures` layout (`gpu.rs:1859-1865`).
- Pipeline layout for effect pass: `[Some(inputs/group0), Some(&uniform_layout), Some(&lut_layout), Some(&reveal_layout)]` (`gpu.rs:892-899` compile path; also `3649-3655`).

### 1.3 Uniform buffers (creation + per-pass write)
- `gpu.rs:943-951` — **frame uniform buffer**: label `"concat pass frame"`, size **32 bytes** (20 bytes rounded to 16-byte alignment), usage `UNIFORM | COPY_DST`.
- `gpu.rs:952-957` — **params uniform buffer**: label `"concat pass params"`, size `max(pass.params.len(), ShaderPass::MIN_PARAMS)` bytes, usage `UNIFORM | COPY_DST`.
- `gpu.rs:958-973` — group 1 bind group (`"concat pass uniforms"`) binds `frame.as_entire_binding()` + `params.as_entire_binding()`.
- Per effect-pass draw (`gpu.rs:4084-4097`):
  - frame block: `[width as f32, height as f32, time, pass.intensity, time - clip_start, 0.0]` (6*f32 = 24 bytes) written to `shader.frame`.
  - params: `pass.params.clone()` resized to `shader.params.size()` then written to `shader.params`.
- Transition draw (`gpu.rs:3775-3779`): frame block `[width, height, time, progress]` (4*f32).
- Mask pass (`gpu.rs:2506-2511`): frame block `[width, height, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]`; params from `MaskStack::params_bytes(stack)`.

### 1.4 LUT / reveal resource creation and identity defaults
- `gpu.rs:3893-3963` `lut_group(lut: Option<&Lut>) -> u64`:
  - default identity: `Lut::identity(2)` (static OnceLock) when `lut` is `None` (`3899-3901`).
  - cache by `lut.id` (`3901-3904`); LRU-ish eviction by `luts_drawn`/`LUT_CACHE=32` (`1072-1075`, `1230-1235`).
  - texture: D3, size `lut.size^3`, format `Rgba16Float`, usage `TEXTURE_BINDING|COPY_DST` (`3906-3922`).
  - upload: f32 values converted to `half::f16` little-endian bytes (`3923-3947`).
  - bind group binds texture view + `self.sampler` (`3948-3961`).
- `gpu.rs:3964-4035` `reveal_group(reveal: Option<&RevealMap>) -> u64`:
  - default identity: `RevealMap::identity()` (static OnceLock) when `None` (`3970-3972`).
  - cache by `reveal.id` (`3972-3975`), `REVEAL_CACHE=64` (`1075`).
  - texture: D2, `reveal.width x reveal.height`, format `R8Unorm`, usage `TEXTURE_BINDING|COPY_DST` (`3976-3991`).
  - upload raw `reveal.gray` bytes with `bytes_per_row = width` (`3992-4011`).
  - bind group binds view + sampler (`4012-4025`).

### 1.5 Render pass execution (normal effect pass)
- `gpu.rs:4065-4135` (inside per-layer/per-pass rendering loop): skip if shader not compiled; handle multi-stage separately; get shader/lut_group/reveal_group; write frame+params; create command encoder + render pass (clear transparent), then:
  - `set_pipeline(&shader.pipeline)` (409? / 4125)
  - `set_bind_group(0, &pool[current].bind_group, &[])` (source texture+sampler)
  - `set_bind_group(1, &shader.bind_group, &[])` (frame+params)
  - `set_bind_group(2, lut_group, &[])`
  - `set_bind_group(3, reveal_group, &[])` (`4130`)
  - `draw(0..3, 0..1)` (fullscreen triangle, no vertex buffer)
  - `queue.submit([encoder.finish()])`; swap current target.
- Multi-stage: `run_stages(...)` at `gpu.rs:4073-4083` (not needed for batch 2; all 6 copied assets are single-pass).

### 1.6 Not found / not used for batch 2
- **Vertex buffer for effect passes:** not found / not used. Effect passes draw a fullscreen triangle from `@builtin(vertex_index)` (`vs_main` at 208-216); no vertex buffer set in effect draw path.
- **Push constants/immediates:** not found. `immediate_size: 0` (`gpu.rs:899`).
- **Compute path for these effects:** not found. Render pipeline + fragment shader only.
- **Separate "WGSL effect host" module:** not found as named module; logic is in `concat-render/src/gpu.rs` (monolithic compositor) plus `concat-core::shader` / `concat-effects` catalogue.

## 2. NexusVL current state (integration points)

### 2.1 What exists
- `crates/nexusvl-editor-engine/src/wgsl/{contract.rs,compile.rs,params.rs,mod.rs}` — contract, naga compile, param packing (batch 1).
- `crates/nexusvl-editor-engine/src/gpu/device.rs` — offscreen wgpu RGBA8 compositor for shape/text overlay (`GpuOverlay::new/render`), wgpu 30, fixed canvas, readback buffer. No effect-pass pipeline.
- `crates/nexusvl-editor-engine/src/gpu/mod.rs` — exports shapes + `GpuOverlay`/`GpuOverlayCompositor`.
- `crates/nexusvl-editor-engine/src/preview/session.rs:9-25` — preview pipeline is `present -> cache -> decode (scheduler) -> compose -> surface.present`; ffmpeg-based decoder per source; CPU composition (`scene_compositor`).
- `crates/nexusvl-editor-engine/src/export/layers.rs:376-390` — export currently warns and skips visual WGSL packages: "A package without an ffmpeg backend (Concat's visual ones are WGSL shaders) warns instead of pretending to render."
- `crates/nexusvl-editor-engine/src/preview/surface.rs` (`BitmapSurface`) already owns RGBA frames suitable for CPU-side post process/readback.

### 2.2 Architectural constraint
NexusVL decode/encode is ffmpeg-centered (preview decoders in `media/ffmpeg`, export builds ffmpeg filter graph in `export/layers.rs`). Concat's renderer owns a full GPU frame compositor; NexusVL does not. Therefore batch 2 must add a **narrow frame-effect pass** (RGBA in -> RGBA out), not a Concat-style whole-scene compositor.

## 3. NexusVL pipeline plan (batch 2)

### 3.1 New module shape (planned, no code in this task)
- `src/wgsl/runtime.rs` (new, feature `wgpu`): `WgslEffectRuntime` owning wgpu device/queue or reusing a dedicated offscreen device.
- `src/wgsl/pass.rs` (new): compiled effect pass (pipeline + frame/params buffers + group1 bind group + params byte layout metadata).
- `src/wgsl/lut.rs` / small helpers: identity LUT 2x2x2 and identity reveal 1x1 upload/cache.
- `src/wgsl/mod.rs`: export runtime types under feature gate.
- Keep `compile.rs/params.rs/contract.rs` as source-of-truth validation/packing; runtime consumes them.

Dependency/feature plan:
- Reuse existing `wgpu` feature dependency (already in engine/Cargo.toml).
- Add `half` dependency only if we follow Concat's `Rgba16Float` LUT upload exactly (recommended for parity). Alternative: use `Rgba32Float` identity LUT to avoid `half` but diverges from Concat (acceptable only for identity-only batch 2; document in code if chosen).
- No glyphon dependency required.

### 3.2 Bind group layouts (must match Concat contract)
Create once per runtime:

| Group | Binding(s) | WGSL | Notes |
|---|---:|---|---|
| 0 | 0 texture_2d<f32>, 1 sampler | `source` / `source_sampler` | per-frame source image (or per-pass ping-pong) |
| 1 | 0 uniform buffer (Frame, 32B), 1 uniform buffer (Params, >=MIN_PARAMS / pass.params.len) | `frame` / `params` | per compiled pass (buffers) + values written per draw |
| 2 | 0 texture_3d<f32>, 1 sampler | LUT | default identity 2x2x2, Rgba16Float + linear sampler |
| 3 | 0 texture_2d<f32>, 1 sampler | reveal map | default identity 1x1 R8Unorm, value 255, linear sampler |

Pipeline layout: `[group0, group1, group2, group3]`, no vertex buffers, `immediate_size 0`, fullscreen triangle vertex shader (`@builtin(vertex_index)`), fragment `fs_main`.

### 3.3 Uniform buffer layout
- **Frame buffer (32 bytes)**, written every draw:
  - bytes 0..23: `size.x(f32), size.y(f32), time(f32), intensity(f32), clip_time(f32), pad(f32=0)`
  - bytes 24..31: zero padding (16-byte alignment, same as Concat 20->32 rounding)
- **Params buffer** (size = `max(compiled.params_len_bytes, 16)`): raw bytes from `params::pack_params()` (already exists). Writer zero-fills tail up to buffer size.
- Validation before write: `pack_params` output length must equal compiled expected params size (or be padded to buffer size only, never truncated).

### 3.4 Per-frame execution
For one effect on one RGBA frame:
1. Ensure source `wgpu::Texture` (RGBA8Unorm/Srgba? **decision below**) sized to frame; upload frame bytes (`queue.write_texture`, padded bytes_per_row as needed).
2. Ensure target texture same size/format + view.
3. Build group0 for source texture view + sampler.
4. `queue.write_buffer(frame_buf, 0, &frame_bytes_32)`.
5. `queue.write_buffer(params_buf, 0, &params_bytes_padded)`.
6. Render pass: clear/load not required (fullscreen replacement), set pipeline, bind groups 0..3, `draw(0..3, 0..1)`.
7. Copy target texture to readback buffer; map/read to tight RGBA bytes.
8. Return RGBA frame + `WgslPassStats` (gpu ms if timestamps later; batch 2 can omit timestamps).

Format decision (important): use `Rgba8Unorm` for effect I/O in batch 2 (matches existing `GpuOverlay` and simplest ffmpeg raw RGBA path). Concat uses half-float working format for HDR/precision; NexusVL preview/export path is SDR RGBA8 today. Document this as an intentional batch-2 limitation (SDR/Unorm); revisit when HDR path lands.

### 3.5 Where the pass lives (preview vs export)

#### Preview (recommended first integration)
- **Hook point:** after frame decode, before `scene_compositor` composition/present.
  - Candidate location: `preview/session.rs` around decoded-frame handling (after `decoder.decode(...)` / cached frame acquisition, before compose) or in `scene_compositor` as an optional per-layer precompose transform.
- **Why after decode, before compose:** effect is per-clip source transform (Concat model). Composing after effect preserves existing blend/mask/overlay ordering. Running after compose would wrongly affect overlays/captions and would require re-linearizing composed output.
- **Why not inside ffmpeg decode:** ffmpeg decoder path is source I/O; effects are timeline/clip semantics and need per-frame params (`time`, `clip_time`, `intensity`, keyframed params later).
- **Surface/present:** keep existing `BitmapSurface` present path unchanged. GPU effect pass returns CPU RGBA bytes in batch 2 (readback). Zero-copy surface texture sharing is a later optimization.

#### Export
- **Hook point (batch 2 minimal):** frame-processing fallback path for clips/layers that carry WGSL-only visual effects: decode source frames to RGBA (ffmpeg), apply WGSL pass(es) CPU-readback, feed processed frames into encoder (ffmpeg rawvideo pipe / image2pipe-style input) for that segment. This is separate from pure filter-graph overlay path.
- **Why not ffmpeg filter graph:** `export/layers.rs` already documents/behaves as "visual Concat WGSL shaders have no ffmpeg backend" (warn/skip at ~376-390). There is no ffmpeg filter that executes arbitrary WGSL package contracts.
- **Why not "after ffmpeg chain" for the same clip:** once ffmpeg has encoded/filter-composed the clip inside a complex filter graph, we no longer have an isolated per-clip RGBA frame to feed WGSL. WGSL must run on the clip image **before** it is composited into the final ffmpeg graph, or the affected segment must be pre-rendered.
- **Batch 2 pragmatic scope:** support WGSL effect in **single-clip / simple export segments** first (or pre-render affected layer clip to temp RGBA/ProRes intermediate), then generalize. If not implemented in batch 2, export keeps honest warning (see 3.7).

### 3.6 LUT / reveal handling (batch 2)
- **group(2) LUT:** bind a real 3D texture + sampler every pass (layout requires it).
  - Build identity LUT equivalent to `Lut::identity(2)` (2x2x2). Concat formula (from `concat-core::shader::Lut::identity`): for each channel index normalized to 0..1.
  - Upload as `Rgba16Float` (preferred parity) or `Rgba32Float` (fallback if no `half` dep). For identity values both are equivalent.
  - Can be a shared singleton bind group in runtime.
- **group(3) reveal:** bind a real 2D texture + sampler every pass.
  - Identity reveal = 1x1 `R8Unorm` pixel value `255` (fully revealed), matching Concat `RevealMap::identity()`.
  - Shared singleton bind group.
- **When real LUT/reveal arrive later:** add cache keyed by id (same strategy as Concat: HashMap + LRU bound). Batch 2 needs only the singletons.

### 3.7 No-GPU / failure behavior (must be honest)
- Runtime constructor returns `Result`; callers handle `Err` by:
  - preview: disable WGSL effect pass for session, emit one warning (log + preview diagnostic) "WGSL GPU effect unavailable: <reason>; rendering without effect".
  - export: record warning in export report/warnings list and skip effect (same class as current "no ffmpeg backend" warning, but explicit GPU-unavailable text). Never silently pretend effect rendered.
- Shader compile/pipeline failure (naga ok but driver refuses, or naga fails): mark pass unavailable, warn once per effect key, fall back to unmodified frame.
- Missing/invalid params: validation error before GPU submit; warning + skip effect for that frame/clip.
- No panic on GPU absence; no silent black/white frame substitution.

## 4. Golden test (concrete)

### 4.1 Package and why
- Package: **`concat.vignette`** (`assets/effects/concat.vignette/effect.wgsl`).
- Why: deterministic, no LUT/reveal dependency, no temporal dependency, obvious spatial signature (dark corners, bright center). Good first golden for "GPU pass actually ran".

### 4.2 Input frame (fixed)
- Input: solid white RGBA8 image, 64x64 px (or 128x128), alpha 255.
  - bytes: `[255,255,255,255]` repeated.
  - Rationale: makes expected result depend only on vignette math + params; easy to assert.

### 4.3 Effect params (fixed)
- Use package defaults from manifest (`radius=0.75`, `softness=0.45`, `strength=0.6`, `color=(0,0,0)`), `intensity=1.0`, `time=0.0`, `clip_time=0.0`.
- Params packing: via existing `params::pack_params()` + manifest param list (no hand-packed bytes in test except maybe expected-length assertion).

### 4.4 Comparison / assertions
Run GPU pass and assert sampled pixels (tolerance per channel `+/-2` for 8-bit rounding / GPU backend variance; if implementation is deterministic on same backend use `+/-1`):
- **Center pixel** `(32,32)` for 64x64: remains near white (vignette weakest at center). Assert `R,G,B >= 245`, `A == 255`.
- **Corner pixel** `(0,0)`: visibly darkened. Assert `R,G,B <= 120` (with defaults above it should be much darker; exact expected value captured during implementation, but test must enforce "corner much darker than center").
- **Relative invariant:** `corner.luma < center.luma - 80`.
- **No accidental identity pass:** at least one corner pixel differs from input by > 20.

Optional stronger golden (batch 2b): store expected RGBA PNG at `crates/nexusvl-editor-engine/tests/goldens/wgsl/concat.vignette.white64.png` and compare with per-pixel max abs diff <= 2 (or 4 for cross-adapter). Initial implementation may generate and commit the golden after first verified run.

### 4.5 Test location / run mode
- Test file: `crates/nexusvl-editor-engine/tests/wgsl_gpu.rs` (new, batch 2).
- Mark as `#[ignore]` (needs real GPU adapter) with name prefix `gpu_`.
- Run command (manual):
  - `cargo test -p nexusvl-editor-engine --features wgpu --test wgsl_gpu -- --ignored --nocapture`
- Fast/CI-safe companion test (no GPU): keep existing `tests/wgsl_host.rs` for contract/compile/pack.

### 4.6 Failure mode (how it catches breakage)
- If shader is not wired (identity output): center/corner delta assertion fails.
- If params are mispacked (wrong radius/strength): corner darkness threshold fails.
- If bind groups/buffers wrong: wgpu validation error or readback all-zero/garbage -> assertions fail.
- If frame uniform time/size wrong in a way that breaks sampling: image differs; for vignette specifically size is irrelevant to normalized UV but time/intensity/params still validated.
- Test prints diagnostic values (`center RGBA`, `corner RGBA`, `delta`) on failure.

## 5. Sub-batches (2-3 steps, each verifiable)

### Batch 2A — runtime skeleton + identity resources (small, no visual effect yet)
- Files: `src/wgsl/runtime.rs` (new), `src/wgsl/mod.rs` (wire), maybe `src/wgsl/pass.rs`.
- Scope: create wgpu device/queue/target/readback; create bind group layouts 0..3; create identity LUT 2x2x2 + identity reveal 1x1; compile one WGSL pass into pipeline + frame/params buffers + group1 bind group.
- Verifiable result: new `#[ignore]` test uploads solid red frame and runs a no-op/passthrough shader (or vignette intensity 0) and reads back same pixels within tolerance. Proves buffer/layout/readback path.
- Est: ~250-350 LOC + ~80 LOC test.

### Batch 2B — real vignette golden pass
- Files: `src/wgsl/runtime.rs`/`pass.rs`, `src/wgsl/params.rs` reuse, `tests/wgsl_gpu.rs`, optional golden PNG.
- Scope: pack real `concat.vignette` params via manifest/defaults, run pass, assert center/corner invariants; add diagnostic output.
- Verifiable result: `cargo test -p nexusvl-editor-engine --features wgpu --test wgsl_gpu -- --ignored` passes on GPU machine.
- Est: ~120-220 LOC impl delta + ~120-180 LOC test.

### Batch 2C — NexusVL hook (preview first, export honest warning)
- Files: `src/preview/session.rs` or `scene_compositor.rs` (minimal hook), `src/export/layers.rs` (warning text refinement only), `src/wgsl/runtime.rs` integration API.
- Scope: optional per-frame WGSL effect application for a single configured effect in preview path (behind feature flag / runtime presence). Export keeps warning but message distinguishes "WGSL shader not yet rendered in export path (GPU pipeline batch 2 partial)" vs generic.
- Verifiable result: manual preview shows vignette on decoded frame; export report contains explicit warning (no silent skip). No ffmpeg filter graph regression.
- Est: ~150-300 LOC.

Total estimate: **~520-870 LOC** production + **~200-360 LOC** tests/docs adjustments, 3-5 files touched/added.

## 6. Risks / decisions to confirm before coding
- `half` crate for Rgba16Float LUT upload (parity) vs Rgba32Float identity-only shortcut.
- wgpu version alignment (NexusVL uses wgpu 30) — API is close to Concat; confirm `RenderPipelineDescriptor` fields match existing `gpu/device.rs`.
- sRGB vs Unorm texture format: batch 2 uses `Rgba8Unorm` to match current RGBA byte path.
- Export path scope: full per-clip WGSL pre-render is larger than preview hook; batch 2C may stop at preview + explicit export warning.
- Multi-effect chain/ping-pong: not in batch 2 (single effect). Design runtime so `apply(source)->target` can be chained later.

## 7. Evidence commands used (for reproducibility)
- `rg -n "struct Frame|...|reveal_group|..." src/crates/concat-render/src/gpu.rs`
- line reads: `gpu.rs:150-240`, `820-940`, `943-990`, `2465-2535`, `3745-3820`, `3885-4025`, `4065-4155`
- NexusVL: `crates/nexusvl-editor-engine/src/gpu/{mod,device}.rs`, `src/preview/session.rs`, `src/export/layers.rs` (wgsl warning at ~376-390)

## 8. Bottom line
Concat's WGSL pass is a fullscreen-triangle render pipeline with 4 bind groups (source, frame+params uniforms, LUT 3D, reveal 2D), fixed 32-byte frame uniform and pass-sized params uniform, identity LUT/reveal fallbacks. NexusVL already has contract+compile+param packing; batch 2 needs the wgpu runtime + readback + golden vignette test, then a narrow preview hook and an honest export warning/path. The largest real risk is export integration (ffmpeg graph vs frame pre-render), not the WGSL pass itself.
