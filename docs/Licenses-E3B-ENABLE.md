# Licenses — E3-B enable runbook (wgpu + glyphon)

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
