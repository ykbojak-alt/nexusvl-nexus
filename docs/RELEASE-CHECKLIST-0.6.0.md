# NexusVL 0.6.0 — release checklist (runbook)

Goal: cut the next release from `master` (all work landing **after** tag `v0.5.0`
= `8191fff`). Format mirrors `docs/recorder/FLIP-RUNBOOK.md`: preconditions →
steps → verification → rollback. Drafted 2026-12-02 by FORGE (W-060-RELEASE-CHECKLIST).

> Version is **0.6.0** here; if it ships as a patch it becomes 0.5.1. Everything
> below assumes 0.6.0 — adjust the three version files and the tag accordingly.

## 0. Preconditions (gate)

- [ ] `master` is green: CI (`ci.yml` — core+cli tests on ubuntu, tsc + i18n + popup diff
      on macos) passes on the commit to release.
- [ ] `RELEASE_NOTES_0.6.0.md` + `.en.md` present and reviewed (already drafted).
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
   `nexusvl-recorder`, and `nexusvl-remote`). Easiest: run `cargo build` (or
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

Check each; a ✅ means in `master` (origin); defer deliberately if unchecked. **Updated
2026-12-02 (W-060-CHECKLIST-2)** — state audited against `origin/master`.

### 2.1 Hard blockers for 0.6.0 (must close before tag)

- [ ] **Editor-страница НЕ СМОНТИРОВАНА (BLOCKER)** — `pages/editor/Editor.tsx` +
      `#/editor/:projectId` route exist in master (`fd99924`), but `shell/Window.tsx` has **no
      `page === "editor"` branch** and **no `go("editor")` caller** → `#/editor` renders
      `<Downloads/>`. Consequence: **Transcribe, annotations panel, Export-with-annotations UI
      are unreachable at runtime** despite the code being committed. Fix owner: **SPARK,
      W-ED-MOUNT** (in progress — `Record.tsx` already has an "Open editor" line in an
      uncommitted WIP). **Do not tag 0.6.0 until the editor page mounts.**
- [ ] **E4 engine review — accept pending** — E4 live-preview engine landed (`72f10a1`,
      W-ED-E4-IMPL A→D: `src/preview/{clock,surface,cache,scheduler,degrade,scene_compositor,
      session}.rs`). ARCH `ARCH-we4revalidate.md` = **non-blocking** findings only (spec
      clarity: name `resolve_canvas`/`resolve_layout`/`LayoutPlan`; E4D parity must route via
      `GpuOverlayCompositor` trait, not tests-only). **CODEX/ARCH final accept still pending.**
      Ship E4 only if accept lands; otherwise note "E4 preview engine in, UX pending".

### 2.2 Done / in master (verified)

- [x] **Recorder flip verify** — `recorder_enabled = cfg!(windows)` + `default =
      ["native-recorder"]` landed (`0bc0ec2`); code in master. *(30 s live re-verify still to be
      run on a real Windows desktop before tag.)*
- [x] **player-trim UI — DONE** (`6dc6e65..105fd45`, `15ab022`) + CODEX HIGH fixes (`105fd45`):
      playback/speed/volume/fullscreen, trim in/out, replace audio, m4a, silence
      scan→remove, mute+precise, waveform, audio-UI, keyboard shortcuts. `docs/PLAYER-GUIDE.md`.
- [x] **silence backend + UI — DONE** (`library_silence_scan` + Remove silences via
      `task_cut_ranges`).
- [x] **`cut_ranges` — DONE** (backend + player UI).
- [x] **annotated export — VERIFIED PASS (CODEX)** — `d5ad410` (Include annotations →
      `editor_export` → `build_render_document`): `CODEX-wannexp.md` **PASS**, pixel-verified
      (`annotations.rendered` 1 vs 0, distinct `document_rev`, red-left pixels 81 vs 63).
      *(Caveat: the checkbox lives on the **unmounted** editor page — see 2.1 blocker.)*
- [x] **presets catalog — 12 presets** (`presets.json`; `1065c59` brought it to **11**,
      `b2057c8` added `mp4-4x5-720x900-draft` → **12**; test
      `catalog_has_mvp_plus_social_layout_presets` asserts `len()==12`). *(DEVIN's report for
      `1065c59` said "11" — correct at that commit; the 12th came one commit later. Trust the
      test, re-count at tag.)*
- [x] **E5-layout/social — LANDED** (`698a544`, +1254 lines: templates, aspects, C3
      precedence, `export/layout_templates.rs`, e2e +219). Engine-only; editor UI wiring pending.
- [x] **nits — F1 / D7 / N1 / N2 FIXED in `c5f7329`**; **E3-A review** (HIGH letterbox, MED-1/2/3)
      + **E2-CROP/PAD** FIXED in `35b7e18`/`bb8b875`.

### 2.3 Deferred / WIP (not blockers — move to 0.6.1 if needed)

- [ ] **Editor E3-B accept — OPEN (code landed, features off)** — `35b7e18`+`480e109`, but
      `wgpu`/`glyphon` **OFF by default** → not in the release build. **Ship 0.6.0 on the ASS
      path** (E3-A). Enabling wgpu = separate step (`docs/Licenses-E3B-ENABLE.md`). Not a blocker.
- [ ] **E4 preview UX / live wiring** — engine in (2.1); actual live-preview UX + accept polish
      can slip to 0.6.1 if not accepted in time.
- [ ] **snapshot / A-B loop (player) — WIP** — `Player.tsx` code only in working tree, **not in
      HEAD**; backend `library_snapshot` absent. **Defer to 0.6.1**, do not gate 0.6.0.
- [ ] **Remaining non-blocking nits** — N3/N4 (E5-layout routing), N6-N9 (docs/tests/feature
      hygiene), D3-D6/D8 (E5-core polish). See `docs/recorder/EDITOR-IMPLEMENTATION.md` §5.

> **0.6.0 minimum (exit):** flip + player + silence/cut + TTS + transcribe + editor-engine
> E0/E1/E2/E3-A/E5-core/E5-layout + annotated export **and the editor-page mount fix** (2.1);
> E3-B stays off (ASS path). E4 live-preview accept, snapshot/AB-loop, E3-B-enable → **0.6.1**.

## 3. Test matrix (run before tag)

Record the actual numbers in the release note or a run log; do not assume counts.

- [ ] **Recorder**: `cargo test -p nexusvl-recorder` (default) and
      `cargo test -p nexusvl-recorder --features wgc-capture,hw-encode` — expect **0
      failed**; `-- --ignored` runs live-WGC smoke (needs an interactive Windows desktop,
      not CI). Last recorded: ~67 default / ~72 with features (4 live-WGC ignored).
- [ ] **Editor-engine**: `cargo test -p nexusvl-editor-engine` (unit, default) — expect 0
      failed; `cargo test -p nexusvl-editor-engine --features cli` and
      `cargo test -p nexusvl-editor-engine --test export_e2e -- --ignored` (real ffmpeg
      e2e). Counts grew with E3-B/E5-layout/E4: re-record at tag time. Reference points seen
      during waves: ~146 lib with `--features wgpu,glyphon` (E3-B, `480e109`), +219 e2e lines
      in E5-layout (`698a544`), E4 preview unit tests (`72f10a1`). Record the exact totals.
- [ ] **Core/CLI**: `cargo test -p nexusvl-core -p nexusvl-cli` (this is what CI runs).
- [ ] **i18n**: `python3 scripts/i18n.py check` (English complete) and
      `python3 scripts/i18n.py check --strict` (all languages) — must print `通过`.
- [ ] **TypeScript**: `npx tsc --noEmit -p .` in `apps/desktop` (no errors).
- [ ] **Popup artifact**: `npm run build:popup` then `git diff --exit-code -- extension/popup`
      (CI enforces this).
- [ ] **gnu-check** (per `AGENTS.md`): `cargo check --target x86_64-pc-windows-gnu
      -p nexusvl-core -p nexusvl-cli -p nexusvl-desktop --tests`.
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

- **In this release (verified in master):** player page + editing (trim/silence/audio/m4a/
  mute/precise/waveform), silence backend+UI, `cut_ranges`, annotated export (CODEX PASS),
  editor-engine E0/E1/E2/E3-A/E5-core/**E5-layout** (`698a544`), **E4 engine** (`72f10a1`,
  accept pending), presets catalog = 12. See `RELEASE_NOTES_0.6.0`.
- **Blocker before tag:** editor page mount (SPARK W-ED-MOUNT) — without it the editor/
  transcribe/annotations/export UI is unreachable even though the code ships.
- **Move to 0.6.1:** E4 preview UX + accept, E3-B *enabled* (wgpu on + license regen),
  snapshot / A-B loop, remaining nits (N3/N4/N6-N9, D3-D6/D8).
- macOS Intel and Linux arm64 assets: not built (same as 0.5.0).
