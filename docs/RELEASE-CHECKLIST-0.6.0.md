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

Check each; a ✅ means in `master`; defer deliberately if unchecked.

- [x] **Recorder flip verify** — `recorder_enabled = cfg!(windows)` + `default =
      ["native-recorder"]` landed (`0bc0ec2`); re-verify: fresh `CAPTAE_HOME`, Record page
      records 30s mic+system, project layout correct, no orphan ffmpeg (see
      `docs/recorder/FLIP-RUNBOOK.md` §Verification). *(Code in master; the 30 s live
      re-verify still has to be run on a real Windows desktop before tag.)*
- [x] **player-trim UI — DONE** (`6dc6e65..105fd45`, 8 commits + CODEX HIGH fixes in
      `105fd45`). Player page `#/player?asset=ID` wired to `task_trim` / `task_convert`
      (m4a) / `library_silence_scan` / `task_cut_ranges` / `library_waveform`; trim in/out,
      replace audio, audio-only m4a, silence scan→keep-ranges→remove, mute + precise cut,
      waveform. Docs: `docs/PLAYER-GUIDE.md`+`.en.md`.
- [x] **silence backend + UI — DONE** — `core: silence detection + keep-range`,
      `library_silence_scan` command, and the **player UI** that calls it (scan → keep
      ranges → **Remove silences** via `task_cut_ranges`). No longer "backend only".
- [x] **`cut_ranges` — DONE** (backend `a8fc8b8`/`a12bd4d` + UI wiring in the player
      trim panel, `task_cut_ranges`).
- [x] **annotations UI — base panel in master** (`f689a14`: `AnnotationsPanel` in
      `Editor.tsx` + `recorder_project_annotations_get/save` in `recorder_cmds.rs`;
      save/delete/Start-End). Further polish with SPARK; not a release blocker.
- [ ] **Editor E3-B accept — OPEN (code landed, features off)** — E3-B GPU compositor
      code is in `master` (`35b7e18`: `src/gpu/` + `export/gpu_overlay.rs`), but the
      `wgpu`/`glyphon` features are **OFF by default** → not in the release build; full
      GPU-parity/evidence review still pending. **Ship with the ASS path** (E3-A, `c5f7329`
      + review fixes `35b7e18`); do **not** block 0.6.0 on enabling wgpu.
- [ ] **E5-layout / E4 — DEFERRED (optional for this release)** — E5 layout/social
      (9:16/1:1/4:5, C3 `layoutTemplate` precedence) and E4 live preview are **not merged**.
      Notes list them as pending; keep the ASS-fallback statement. Do **not** block on them.
- [x] **nits — F1 / D7 / N1 / N2 FIXED in `c5f7329`** (E3-A):
  - [x] **F1** — `ExportJob::retry()` installs a fresh cancel token (sticky-cancel fixed;
        unit+e2e regressions added).
  - [x] **D7** — `ExportSettingsWire` custom `Deserialize`, canon wins + `legacy_conflicts`
        recorded (no `duplicate field` hard error); tests added.
  - [x] **N1** — `RenderDocument::revision()` hashes effective resolved layout/canvas/fps;
        preset writeback stable (was the E4-cache blocker; now unblocked).
  - [x] **N2** — shared `annotations::load` used by contract + export (legacy/raw unified).
  - [x] **E3-A review (CODEX)** — HIGH letterbox coords, MED-1 fallback panic, MED-2
        `ass_color` multibyte panic, MED-3 ASS field injection — FIXED in `35b7e18`.
  - [x] **E2-CROP / E2-PAD** — FIXED in `35b7e18`+`bb8b875` (crop-aware cursor/pulse/zoom;
        `zoom.paddingPx` applied).

> Remaining non-blocking nits (do not gate 0.6.0): N3/N4 (E5-layout routing), N6-N9
> (docs/tests/cargo-feature hygiene), D1/D2 (E5-layout), D3-D6/D8 (E5-core polish). See
> `docs/recorder/EDITOR-IMPLEMENTATION.md` §5 for the full tracker.

## 3. Test matrix (run before tag)

Record the actual numbers in the release note or a run log; do not assume counts.

- [ ] **Recorder**: `cargo test -p nexusvl-recorder` (default) and
      `cargo test -p nexusvl-recorder --features wgc-capture,hw-encode` — expect **0
      failed**; `-- --ignored` runs live-WGC smoke (needs an interactive Windows desktop,
      not CI). Last recorded: ~67 default / ~72 with features (4 live-WGC ignored).
- [ ] **Editor-engine**: `cargo test -p nexusvl-editor-engine` (unit, default) — expect 0
      failed; `cargo test -p nexusvl-editor-engine --features cli` and
      `cargo test -p nexusvl-editor-engine --test export_e2e -- --ignored` (real ffmpeg
      e2e). Last recorded: 100 unit + 9 e2e.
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

- **In this release:** player page + in-player editing (trim/silence/audio/m4a/mute/precise/
  waveform), annotations UI base panel, `cut_ranges`, silence backend+UI — DONE (see
  `RELEASE_NOTES_0.6.0`).
- **Pending (not in 0.6.0):** E3-B *enabled* (code landed, features off), E5-layout/social,
  E4 live preview. Non-blocking nits: N3/N4/N6-N9, D1-D8 (except N-domains now fixed).
- macOS Intel and Linux arm64 assets: not built (same as 0.5.0).
