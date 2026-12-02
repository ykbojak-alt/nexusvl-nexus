# Licenses — E3-B enable runbook (wgpu + glyphon)

> **S0 update (2026-12-03, DEVIN W-070-E3B-S0):** opt-in verification done —
> **GO for S1 opt-in beta**. Feature combos verified compiling on
> `stable-msvc` and `x86_64-pc-windows-gnu` (`--tests`), real-GPU export
> smoke + CPU/GPU parity e2e green, licenses regen clean (GPU crates
> correctly absent — feature still off), perf probe 33.5 fps @720p30.
> See §5 for exact flags and evidence. Feature remains **off by default**.

Short runbook for the moment the **E3-B GPU compositor** ships with its feature **on**. Until
then the code is in `master` (`35b7e18` + `480e109`) but `wgpu`/`glyphon` are `optional` and
**off by default**, so the GPU crates are **not** in the release build and **must not** appear
in the live notices.

Owner: FORGE (t2). Status as of 2026-12-02: **prep done, waiting on the enable decision**.

## 0. When to run this

Only when the desktop release build actually compiles the GPU path. Two ways to enable:

- **Feature wiring (preferred):** enable the `glyphon` feature (it implies `wgpu`) on the
  engine dependency in `apps/desktop/src-tauri/Cargo.toml`:
  ```toml
  nexusvl-editor-engine = { path = "../../../crates/nexusvl-editor-engine", features = ["glyphon"] }
  ```
- **Or default-on:** flip `default = ["headless", "glyphon"]` in
  `crates/nexusvl-editor-engine/Cargo.toml`.

After either change, **verify the crates really enter the build** before touching licenses:
```bash
export RUSTUP_HOME='D:\tools\rustup' CARGO_HOME='D:\tools\cargo'
export PATH="/d/tools/rustup/toolchains/stable-x86_64-pc-windows-msvc/bin:/d/tools/cargo/bin:$PATH"
cargo tree -p nexusvl-desktop -e normal | grep -E "wgpu|glyphon|naga|cosmic-text" | head
```
Expect a non-empty list (~80 new crates; editor-engine normal tree 47 → 127 as measured
2026-12 with `cargo tree -p nexusvl-editor-engine [--features wgpu,glyphon]`). If the grep
is still empty, the feature did not take — **stop**, do not edit notices.

## 1. What FORGE already did (prep, in `master`)

- **`licenses/README.md`** — "GPU stack" section updated: deps declared optional/off-by-default;
  enabling adds ≈+80 crates (all permissive); copyleft rule recorded (reject
  GPL/LGPL/AGPL/SSPL-only; accept permissive and "permissive OR copyleft", elect permissive).
- **Copyleft audit (done):** the wgpu+glyphon subtree (163 crates) has **no GPL-only / LGPL /
  MPL**; the only GPL-tagged entry is `self_cell 1.3.0` = `Apache-2.0 OR GPL-2.0-only` → used
  under **Apache-2.0**. AGPL-3.0-or-later project is compatible.
- **`THIRD_PARTY_NOTICES.md` §2** — draft attribution rows for `wgpu 30.0.2`, `glyphon 0.12`,
  `pollster 0.4`, `bytemuck 1.25` are staged inside an **HTML comment** (`<!-- DRAFT … -->`),
  explicitly marked "DO NOT ENABLE until the feature ships".
- **Baseline regenerated:** `scripts/gen-licenses.py` was run on `35b7e18` → `wgpu`/`glyphon`
  correctly **absent** from `licenses/rust-crates.md` (they are not in the build yet).

Nothing else is required from prep — the rest happens at enable time (below).

## 2. What remains when the feature is turned on (checklist)

Run in order; each step has a verification.

- [ ] **1. Regen licenses** (the only input change is the new build graph):
  ```bash
  python3 scripts/gen-licenses.py
  ```
  - [ ] Verify `licenses/rust-crates.md` now **contains** `wgpu`, `glyphon`, `naga`,
        `cosmic-text`, `swash`, `fontdb`, `pollster`, `bytemuck` (grep).
  - [ ] Verify the crate count grew (~80 new crates; record the exact number in the PR/report).
  - [ ] `licenses/rust-crates-mobile.md` unchanged (GPU path is desktop-only) unless mobile
        also enables it.
  - [ ] Commit `licenses/` regenerated output (do **not** hand-edit the table).

- [ ] **2. Uncomment the draft rows** in `THIRD_PARTY_NOTICES.md` §2:
  - [ ] Delete the `<!-- DRAFT … -->` wrapper `<!--` / `-->` lines so the four rows become a
        live part of the §2 table.
  - [ ] Reconcile the row text with what `gen-licenses.py` actually emitted (license
        expression, transitive set, copyright lines). The draft was pre-written; make it match
        the generated truth — do not trust the draft versions over the output.
  - [ ] Confirm `self_cell` shows as `Apache-2.0 OR GPL-2.0-only` (used under Apache-2.0).

- [ ] **3. Version-bump check** — the GPU stack pulls new versions; make sure the display
  version in notices matches the real lock:
  - [ ] `grep -A1 'name = "wgpu"' Cargo.lock` and `glyphon`, `naga`, `cosmic-text` → confirm
        the numbers in the uncommented rows equal `Cargo.lock` (e.g. `wgpu 30.0.2`,
        `glyphon 0.12.0`).
  - [ ] If `wgpu`/`glyphon` minor bumped during the enable PR, update the row versions + the
        `licenses/README.md` "≈+80 crates" note if the count moved materially.

- [ ] **4. Sanity checks before tagging:**
  - [ ] `cargo tree -p nexusvl-desktop -e normal | grep -cE "wgpu|glyphon"` > 0.
  - [ ] `python3 scripts/i18n.py check --strict` → `通过` (no new UI text expected, but keep it
        green).
  - [ ] `cargo test -p nexusvl-editor-engine --features wgpu,glyphon` → green (GPU smokes).
  - [ ] Spot-read `THIRD_PARTY_NOTICES.md` §2 — the four rows render (not inside a comment),
        and no leftover `DRAFT` markers remain.

## 3. Rollback

If the feature is turned on and then reverted (back to off), the license artifacts must go
back too:
- Re-run `python3 scripts/gen-licenses.py` (the GPU crates disappear from `rust-crates.md`).
- Re-comment the §2 rows (restore the `<!-- -->` wrapper) so live notices don't claim unbundled
  crates.

## 4. Notes

- `gen-licenses.py` needs `cargo` on `PATH` (see §0 env block) and `cargo fetch --locked`
  beforehand for offline metadata of Windows/Linux crates.
- The Android section of the generator is skipped on Windows (no `gradlew.bat`); that does not
  affect the desktop GPU rows.
- These four deps are all **permissive**; the audit found no copyleft blocker. The only
  GPL-tagged transitive is dual-licensed and elected as Apache-2.0.

## 5. S0 verification record (2026-12-03, DEVIN)

Feature graph (`crates/nexusvl-editor-engine/Cargo.toml`):

| Feature | Implies | Contents |
|---|---|---|
| `wgpu` | — | offscreen wgpu context (`gpu/device.rs`), `gpu::probe()`, `GpuOverlay` |
| `preview` | `wgpu` | E4 preview session (CPU compositor path compiles regardless) |
| `glyphon` | `wgpu` | glyphon/cosmic-text text stack + `GpuOverlayCompositor` + `gpu_overlay` export |

Minimal combos for CI/dev:

```bash
# engine only, full GPU overlay path (what S0 verified):
cargo check -p nexusvl-editor-engine --features preview,glyphon --tests
cargo test  -p nexusvl-editor-engine --features preview,glyphon --lib
cargo test  -p nexusvl-editor-engine --features preview,glyphon --test export_e2e -- --ignored

# gnu target (Windows/Linux parity gate per AGENTS.md):
cargo check --target x86_64-pc-windows-gnu -p nexusvl-editor-engine --features preview,glyphon --tests

# desktop crate does NOT enable these features — enabling for a release
# build means adding `features = ["glyphon"]` to the engine dep in
# apps/desktop/src-tauri/Cargo.toml (§0 above), then re-running §1-§4.
```

S0 evidence (this machine, real NVIDIA adapter — `gpu_overlay::available() == true`):

- `cargo check --features preview,glyphon --tests` clean on `stable-msvc` AND
  `x86_64-pc-windows-gnu` (only pre-existing `MAX_LAYERS` unused-import warning).
- `cargo test --features preview,glyphon --lib` → **249/249** incl. real-GPU smokes
  (`gpu_render_produces_annotation_and_caption_pixels`,
  `preview_overlay_matches_export_compositor_pixels`).
- e2e (real ffmpeg + adapter): `e2e_gpu_overlay_annotations_and_captions` ok;
  new `e2e_gpu_cpu_overlay_parity` ok — GPU export backend = `GpuCompositor`,
  frame-vs-source alignment verified at 3 timestamps (same-time always beats
  +0.4s-shifted), ASS-fallback path byte-comparable when no adapter.
- Parity metric (reported, not gated): cpu-vs-gpu `diff_frac = 0.33` at 64x48
  test canvas with box+text+caption coverage — dominated by glyphon-vs-libass
  rasterization on a tiny canvas; ASS is the documented approximation,
  GpuCompositor is the E4 parity reference. S1 should add a perceptual-diff
  grade on a realistic canvas before calling parity "done".
- Perf probe (`render_overlay` standalone): 1280x720 @30fps, 90 frames →
  **33.5 fps render (29.9 ms/frame)** including RGBA readback + qtrle encode —
  roughly real-time at 720p30; bottleneck is intermediate .mov encode/decode,
  not GPU raster. Realistic-length benchmark still owed for S1.
- `scripts/gen-licenses.py` re-run: `licenses/rust-crates.md` diff = own-crate
  version bumps only (0.5.0→0.6.0); wgpu/glyphon correctly absent (feature off).
- `THIRD_PARTY_NOTICES.md` §2 DRAFT rows already staged (HTML comment) —
  unchanged, still correctly inert while the feature is off.

Debug aids added (env-gated, no-ops by default):
`NEXUSVL_DEBUG_FFMPEG_STDERR=1` dumps ffmpeg argv on success+failure;
`NXV_DUMP_FRAMES=<dir>` in e2e keeps parity mp4s/PNG frames and the
intermediate `gpu_overlay_export.mov`; `NXV_PROBE_W/H/FPS/FRAMES` scales the
standalone overlay-render probe.

**GO for S1 (opt-in beta):** compile matrix green on both Windows targets,
real-adapter export produces temporally-correct output with overlay pixels
landing, honest ASS fallback intact, license posture clean. Conditions for S1:
perceptual parity grade at realistic resolution, longer-render perf numbers,
and the enable-path license regen (§1-§4 above) when the feature actually ships.
