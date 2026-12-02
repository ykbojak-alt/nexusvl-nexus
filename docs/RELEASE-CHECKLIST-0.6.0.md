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

- [ ] **Recorder flip verify** — `recorder_enabled = cfg!(windows)` + `default =
      ["native-recorder"]` landed (`0bc0ec2`); re-verify: fresh `CAPTAE_HOME`, Record page
      records 30s mic+system, project layout correct, no orphan ffmpeg (see
      `docs/recorder/FLIP-RUNBOOK.md` §Verification).
- [ ] **player-trim UI** — SPARK delivery. Currently the `cut_ranges`/`task_cut_ranges`
      backend exists (`a8fc8b8`/`a12bd4d`) but **no TS/TSX invokes it**; if not landed,
      ship without and keep the note "backend only, UI later".
- [ ] **Editor E3–E5 (optional)** — E3 (GPU annotations/captions, wgpu+glyphon), E5-layout,
      E4 (live preview) are **optional** for this release; if not merged, the notes already
      list them as pending and ASS-fallback covers annotations. Do **not** block the
      release on E3+.
- [ ] **nits** (from `ARCH-wefinalconsistency.md`, `CODEX-wede1e5review.md`):
  - [ ] **F1** — sticky cancel token: `retry()` after cancel stays `Cancelled` forever
        (`job.rs` reuses one `Arc<AtomicBool>`). **MED** — fix or document.
  - [ ] **D7** — legacy+canon both present (`preset`+`presetId`, `speed`+`encoderPreset`)
        → serde `duplicate field` hard error, not "canon wins + warning" (E0.10 rule 3).
        Needs custom `Deserialize` or an explicit documented decision.
  - [ ] **N1** — `document_rev` unstable under preset writeback (raw vs resolved rev);
        **blocks E4 cache/job identity** — fix before E4, can land now as a small PR.
  - [ ] **N2** — export reads annotations via raw `from_str<AnnotationDocument>`, while
        validate supports legacy array `from_legacy`; unify with one
        `load_annotation_document(path,w,h)`.

> N1 is only hard-blocking for **E4**; F1 for **job retry UX**; D7/N2 are hygiene — for a
> 0.6.0 with E3/E4 deferred they are "fix or document", not release blockers.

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

- E3/E4/E5-layout, silence-trim UI, player-trim UI: pending (see `RELEASE_NOTES_0.6.0`).
- macOS Intel and Linux arm64 assets: not built (same as 0.5.0).
