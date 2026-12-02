# NexusVL 0.6.0 — release checklist (runbook)

Goal: cut the next release from `master` (all work landing **after** tag `v0.5.0`
= `8191fff`). Format mirrors `docs/recorder/FLIP-RUNBOOK.md`: preconditions →
steps → verification → rollback.

> **Updated 2026-12-02 (W-060-CHECKLIST-3)** — merge-gate re-audited against
> `origin/master`. The editor epic is **COMPLETE**: E0–E5 + E4 engine + E4D desktop,
> accepted by CODEX + ARCH (see `docs/recorder/EDITOR-EPIC-STATUS.md`). The
> **editor page is MOUNTED** (`a1fce3a`, `Window.tsx` `page === "editor"` +
> `Record.tsx` "Open editor"). Snapshot/AB-loop (`886205b`) and split-at-playhead
> (`ed8c0bb`) are in `origin`. CODEX `W-060-FINAL-SWEEP` = **PASS** (i18n strict,
> tsc, cargo check — on `ae044da`; unaffected by later docs/i18n commits).

> Version is **0.6.0** here; if it ships as a patch it becomes 0.5.1. Everything
> below assumes 0.6.0 — adjust the three version files and the tag accordingly.

## 0. Preconditions (gate)

- [ ] `master` is green: CI (`ci.yml` — core+cli tests on ubuntu, tsc + i18n + popup diff
      on macos) passes on the commit to release.
- [ ] `RELEASE_NOTES_0.6.0.md` + `.en.md` present, updated to HEAD fact (mount/snapshot/
      split no longer "pending"; see W-060-CHECKLIST-3 relnotes sync).
- [ ] Merge-gate items in §2 resolved or explicitly deferred (with a note in the notes).
- [ ] Owner decision recorded: **unsigned alpha vs signed**. If secrets are not wired,
      ship unsigned and say so in the notes (block below in RELEASE_NOTES_0.6.0).

## 1. Version bump 0.5.0 → 0.6.0

Bump mirrors commit `8191fff` (+ `3ba2897` for the lock). Three manifest files + the lock:

1. `Cargo.toml` → `[workspace.package] version = "0.6.0"` (line ~6).
2. `apps/desktop/package.json` → `"version": "0.6.0"` (line ~4).
3. `apps/desktop/src-tauri/tauri.conf.json` → `"version": "0.6.0"` (line ~4).
4. `Cargo.lock` → the six workspace members move `0.5.0 → 0.6.0`
   (`nexusvl-cli`, `nexusvl-core`, `nexusvl-desktop`, `nexusvl-editor-engine`,
   `nexusvl-recorder`, `nexusvl-remote`). Easiest: run `cargo build` (or
   `cargo metadata`) once after editing `Cargo.toml` so cargo rewrites the lock, then
   confirm `git diff Cargo.lock` shows only version lines.

Commands (toolchain note — Windows local uses `D:\tools`):

```bash
export RUSTUP_HOME='D:\tools\rustup' CARGO_HOME='D:\tools\cargo'
export PATH="/d/tools/rustup/toolchains/stable-x86_64-pc-windows-msvc/bin:/d/tools/cargo/bin:$PATH"
# after editing the 3 files:
cargo metadata --format-version 1 >/dev/null   # refreshes Cargo.lock
git diff --stat Cargo.toml apps/desktop/package.json apps/desktop/src-tauri/tauri.conf.json Cargo.lock
```

Commit: `chore: bump version to 0.6.0 for upcoming release`.

## 2. Merge-gate (what must be in before the bump/tag)

Check each; a ✅ means in `master` (origin). **Updated 2026-12-02 (W-060-CHECKLIST-3)**;
state audited against `origin/master` = `5af202c`.

### 2.1 Hard blockers for 0.6.0 (must close before tag)

- [x] **Editor page MOUNTED** — `a1fce3a` (W-ED-MOUNT): `shell/Window.tsx` now has
      `page === "editor"` → `<Editor/>`, and `Record.tsx` has an **Open editor** button
      (`go("editor", { projectId })`). `#/editor` reaches Transcribe / annotations / Export.
      *(Previously the #1 blocker — CLOSED.)*
- [x] **E4D desktop review — ACCEPT** — E4D preview panel + commands (`21cbab4`, `e79a0ff`,
      `0b42d37`, `fee4716`), CODEX `we4dreview` **PASS WITH NITS** + ARCH `we4dacc` self-accept.
      §13 parity **GREEN** (`fee4716` evidence: letterbox mean 3.96/max 12.71, fill-crop
      mean 1.52/max 4.32). `EDITOR-EPIC-STATUS.md` marks E4D **DONE ACCEPT**.
- [x] **Editor epic COMPLETE (E0–E5 + E4 + E4D)** — coding done and reviewed; see
      `EDITOR-EPIC-STATUS.md` §1/§2. No release-gating HIGH left: `E4D-GAP` and
      `E4-PARITY` are **GREEN/closed** (`EDITOR-IMPLEMENTATION.md` §5).

### 2.2 Done / in master (verified)

- [x] **Recorder flip verify** — `recorder_enabled = cfg!(windows)` + `default =
      ["native-recorder"]` landed (`0bc0ec2`). *(30 s live re-verify still to be run on a
      real Windows desktop before tag — manual smoke, see §3.)*
- [x] **player-trim UI — DONE** (`6dc6e65..105fd45`, `15ab022`) + CODEX HIGH fixes (`105fd45`):
      playback/speed/volume/fullscreen, trim in/out, replace audio, m4a, silence
      scan→remove, mute+precise, waveform, audio-UI, keyboard shortcuts. `docs/PLAYER-GUIDE.md`.
- [x] **snapshot + A-B loop — DONE, in origin** — `886205b` (W-PLAYER-SNAPSHOT-LOOP):
      `handleSnapshot` / `handleToggleAbLoop` in `Player.tsx`, backend `library_snapshot`
      in `library_cmds.rs:273`. *(Was "WIP/worktree-only" in CHECKLIST-2 — now in HEAD.)*
- [x] **split-at-playhead — DONE, in origin** — `ed8c0bb` (W-PLAYER-SPLIT): split button +
      `Split`/`Split at playhead`/`Split completed`/`Couldn't split`/`Created two new assets`
      keys (en+ru in HEAD; de/es/fr/ja/ko filled in `0d02430`).
- [x] **silence backend + UI — DONE** (`library_silence_scan` + Remove silences via
      `task_cut_ranges`). **`cut_ranges` — DONE** (backend + player UI).
- [x] **annotated export — VERIFIED PASS (CODEX)** — `d5ad410` (Include annotations →
      `editor_export` → `build_render_document`): `CODEX-wannexp.md` **PASS**, pixel-verified
      (`annotations.rendered` 1 vs 0, distinct `document_rev`, red-left pixels 81 vs 63).
      *(Checkbox now reachable: editor page is mounted.)*
- [x] **annotations UI — DONE** — `f689a14`, `731aea4` (canvas drawing + playback sync +
      edit/delete), on the now-mounted editor page.
- [x] **presets catalog — 12 presets** (`presets.json`; `1065c59` brought it to **11**,
      `b2057c8` added `mp4-4x5-720x900-draft` → **12**; test
      `catalog_has_mvp_plus_social_layout_presets` asserts `len()==12`). *(Re-count at tag.)*
- [x] **E5-layout/social — LANDED** (`698a544`, +1254 lines: templates, aspects, C3
      precedence, `export/layout_templates.rs`, e2e +219).
- [x] **nits — F1 / D7 / N1 / N2 FIXED in `c5f7329`**; **E3-A review** (HIGH letterbox, MED-1/2/3)
      + **E2-CROP/PAD** FIXED in `35b7e18`/`bb8b875`; **E3B-N1/N2/N3/N4, E4-N1, E4D-N1,
      WPV-1/2/3, E5L-N1/N2/N3 CLOSED** per `EDITOR-IMPLEMENTATION.md` §5 (final tracker
      consolidation `5af202c`); **W-NITS-BACKLOG-1/2/3** landed (`3ffcc2b`, `b87e20b`, N3).
- [x] **i18n common.json de/es/fr/ja/ko — 0 missing vs en** — editor + split + snapshot keys
      all filled (`ae044da`, `0d02430`); whole common catalog now 100% for the 5 locales.
- [x] **CODEX W-060-FINAL-SWEEP — PASS** — i18n strict `通过`, tsc EXIT=0, `cargo check
      --workspace` EXIT=0 (`CODEX-w060finalsweep.md`, on `ae044da`; later commits are
      docs/i18n only — surface unchanged).

### 2.3 Deferred / WIP (not blockers — move to 0.6.1)

- [ ] **Editor E3-B GPU *enabled* — deferred** — `35b7e18`+`480e109` landed, but `wgpu`/
      `glyphon` are **OFF by default** → not in the release build. **Ship 0.6.0 on the ASS
      path** (E3-A). Enabling = separate step (`docs/Licenses-E3B-ENABLE.md`). Not a blocker.
- [ ] **E4D native GPU preview surface — behind `preview` feature (OFF)** — the preview
      **command path** works without the feature (bitmap fallback); the native wgpu surface
      (`try_native_surface`) returns an honest error without `feature = "preview"` →
      bitmap fallback in-pane. Enabling the native surface = a feature build (per its own
      note). **Ship with bitmap fallback.**
- [ ] **Remaining non-blocking nits (§5)** — E4D-N2..N10 (preview UX/tests/pump-lock/
      debounce/a11y/dpi/preset alignment), N3/N4/N6-N9 (E5-layout residual, docs/tests/
      feature hygiene), D3-D6/D8 (E5-core polish), E5L-N4 (CODEX runtime evidence). All
      LOW/MED, target **0.6.1** (see `EDITOR-IMPLEMENTATION.md` §5).

> **0.6.0 minimum (exit):** recorder flip + player (trim/silence/audio/m4a/waveform/
> **snapshot**/**AB-loop**/**split**) + TTS + transcribe + **touched editor page (mounted)**
> with annotations canvas + export (12 presets incl 4:5/ladder) + annotated export; editor-engine
> E0–E5 + E4 engine + E4D desktop **accepted**. E3-B GPU *enabled*, native preview surface,
> remaining LOW/MED nits → **0.6.1**.

## 3. Test matrix (run before tag)

Record the actual numbers in the release note or a run log; do not assume counts.

- [ ] **Recorder**: `cargo test -p nexusvl-recorder` (default) and
      `cargo test -p nexusvl-recorder --features wgc-capture,hw-encode` — expect **0
      failed**; `-- --ignored` runs live-WGC smoke (needs an interactive Windows desktop,
      not CI). Last recorded: ~67 default / ~72 with features (4 live-WGC ignored).
- [ ] **Editor-engine**: `cargo test -p nexusvl-editor-engine` (unit, default) — expect 0
      failed; `cargo test -p nexusvl-editor-engine --features cli` and
      `cargo test -p nexusvl-editor-engine --test export_e2e -- --ignored` (real ffmpeg
      e2e). Counts grew with E3-B/E5-layout/E4/E4D — re-record at tag. Reference points:
      ~146 lib with `--features wgpu,glyphon` (E3-B), +219 e2e lines in E5-layout, E4
      preview unit tests + E4D parity evidence (`fee4716`). Record exact totals.
- [ ] **Core/CLI**: `cargo test -p nexusvl-core -p nexusvl-cli` (this is what CI runs).
- [ ] **i18n**: `python3 scripts/i18n.py check` (English complete) and
      `python3 scripts/i18n.py check --strict` (all languages) — must print `通过`.
- [ ] **TypeScript**: `npx tsc --noEmit -p .` in `apps/desktop` (no errors).
- [ ] **Popup artifact**: `npm run build:popup` then `git diff --exit-code -- extension/popup`
      (CI enforces this).
- [ ] **gnu-check** (per `AGENTS.md`): `cargo check --target x86_64-pc-windows-gnu
      -p nexusvl-core -p nexusvl-cli -p nexusvl-desktop --tests`.
- [ ] **Manual smoke (not CI)**: on a real Windows desktop — recorder flip on by default,
      record 20 s, open a project → **Open editor** → annotations canvas draw → Transcribe →
      Export with **Include annotations**; open player → **Save frame**, **AB-loop A→B**,
      **Split at playhead**.
- [ ] **CI 3 platforms** green: `ci.yml` (ubuntu tests + macos tsc/i18n/popup);
      release workflows `release-winlinux.yml` (windows-2022 msvc + ubuntu-22.04) and
      `release-macos.yml` (macos-15, aarch64).

## 4. Tag + GitHub release

1. Create the tag on the bump commit: `git tag -a v0.6.0 -m "NexusVL 0.6.0"` and push it
   (`git push origin v0.6.0`).
2. Run the asset workflows (manual `workflow_dispatch`, input `tag=v0.6.0`,
   `upload=true`): `release-winlinux.yml` → Windows NSIS `.exe` (`-setup.exe`), Linux
   `.deb` + `.AppImage`; `release-macos.yml` → macOS `.dmg` (arm64). Same 4 assets as 0.5.0.
3. Create the GitHub Release from the tag with body = `RELEASE_NOTES_0.6.0.md` (ru) — or
   `.en.md` for the English body. Attach the 4 assets (uploads via `gh release upload
   --clobber` from the workflows, or manually).
4. Confirm the release page lists exactly: `NexusVL_…-setup.exe` (Win x64), `.deb` +
   `.AppImage` (Linux x64), `.dmg` (macOS arm64).

> Unsigned alpha: if signing is not wired (§5), the `.exe`/`.dmg` are unsigned —
> SmartScreen/Gatekeeper warnings expected; keep the notes' disclaimer.

## 5. Post-release: updater / latest.json (only once signing is resolved)

Auto-update stays dead until a **signed** `latest.json` exists (0.4.0 shipped without it).
When owner secrets land (0.5.0-B/C):

- [ ] Updater signing key in CI `release` env: `TAURI_SIGNING_PRIVATE_KEY` +
      `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — **reuse the existing keypair**
      (`keys/updater.key`, pubkey `507C2A9A…` embedded in `tauri.conf.json`); do **not**
      rotate (rotating breaks update verification for every installed client).
- [ ] Per `.sig` emitted next to each bundle (`.exe.sig`, `.dmg`/`.app.tar.gz.sig`,
      `.deb.sig`, `.AppImage.sig`).
- [ ] `scripts/release-sign-updates.sh` generates the 4-platform `latest.json` (needs a
      draft release + all 4 assets + CI SHA256 logs + `keys/updater.key`); publish it.
- [ ] Verify E2E: an installed 0.5.0 client sees and applies the 0.6.0 update on at least
      Windows and one of macOS/Linux.
- [ ] If signing is **not** resolved: skip this section, keep the notes' "auto-update not
      live" limitation, ship unsigned.

## Rollback

- Bad build → delete the release + tag (`git tag -d v0.6.0`, delete the GH release), fix on
  `master`, re-tag with a new patch (`v0.6.1`). Assets are `--clobber`-replaceable.
- Bad bump only → revert the bump commit; nothing else depends on it.
- Update regression (once latest.json is live) → republish a corrected `latest.json`
  pointing at the previous good version; never publish a `latest.json` whose `.sig` does
  not match the asset bytes.

## Notes / non-blockers

- **In this release (verified in origin):** recorder flip; player (trim/silence/audio/m4a/
  mute/precise/waveform/audio-UI/keyboard/**snapshot**/**AB-loop**/**split**); silence
  backend+UI; `cut_ranges`; **mounted editor page** with annotations canvas + transcribe +
  export; editor-engine **E0–E5 + E4 engine + E4D desktop (accepted CODEX+ARCH)**;
  annotated export (CODEX PASS); presets = **12** (incl 4:5/ladder).
- **Not a blocker (0.6.1):** E3-B GPU *enabled* (wgpu on + license regen), native **preview
  surface** (behind `preview` feature, OFF — bitmap fallback ships), remaining LOW/MED
  nits (E4D-N2..N10, N3/N4/N6-N9, D3-D6/D8, E5L-N4).
- macOS Intel and Linux arm64 assets: not built (same as 0.5.0).
