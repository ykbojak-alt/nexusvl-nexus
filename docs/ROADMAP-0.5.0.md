# NexusVL 0.5.0 — Roadmap: platforms, trust, auto-update

Status: **in progress** (scope locked with owner 2026-12-01, reviewed by FORGE;
release v0.5.0 tagged on `8191fff` — recorder backend, **no flip**).
Theme: **no new features** — ship 0.4.0 recorder to all platforms, make in-app
updates actually work, and sign everything.

## Status (2026-12-01, release run)

| Item | Status | Note |
|---|---|---|
| **A** — platform assets | 🟢 **release running** | 3/3 testfire green (win/mac/linux build); assets uploading. **Signing postponed** — this alpha is unsigned. |
| **B** — signed `latest.json` | 🟡 **prep done → blocked** | checklist + CI design done (`docs/release/ARCH-wupdaterci.md`, FORGE-w050bprep). **Blocked on owner secrets** (updater key → `release` env). |
| **C** — code signing | 🟡 **prep done → blocked** | audit done (FORGE-w050cprep): macOS path ready in scripts, Windows Authenticode still to-write. **Blocked on owner certs/secrets.** |
| **E** — recorder polish | 🟢 **done for 0.5.0** | permissions UI + batch ops shipped; TCC onboarding before arrows; vector annotations → later. |

**v0.5.0 shipped WITHOUT recorder flip** (`recorder_enabled` still `false`) and
**without signing** — B/C/`flip` are the work remaining after owner provides secrets.

**После тега `v0.5.0` в `master` накопился багаж для следующего релиза** (flip `0bc0ec2`,
editor shell + transcribe, TTS Fish Audio, silence-trim backend, editor-engine
E0/E1/E2/E5-core). Он **не входит в 0.5.0** — см. `docs/ROADMAP-0.6.0.md` (черновик).

## Scope (owner decisions)

| # | Item | Priority | Notes |
|---|---|---|---|
| A | Platform assets: macOS **aarch64** `.dmg` + Linux **x86_64** `.deb`/`.AppImage` in the release | P1 | Workflows already build them (`release-macos.yml`, `release-winlinux.yml`); maintainer-run builds + asset upload. Runbooks: `docs/release/ARCH-macos-runbook.md`, `docs/release/ARCH-linux-runbook.md`. Known limitation: no macOS Intel, no Linux arm64. |
| B | Signed `latest.json` + updater E2E | P1 | Updater is configured (`releases/latest/latest.json`, `requireSignedVersion: true`) but 0.4.0 shipped without it → auto-update dead. `latest.json` requires **all 4 platform bundles + .sig** or `release-sign-updates.sh` refuses — so B starts only after A is fully done. Design: `docs/release/ARCH-wupdaterci.md`. |
| C | Code signing: Windows Authenticode (free OV/EV cert) + macOS Developer ID + notarization | P2 | Owner confirmed both certificates exist + Mac runner; Windows cert is free OV/EV — **EV NOT wanted** (no SmartScreen bypass since 2024). Signing-cost research: `docs/release/ARCH-wsigning.md`. |
| E | Recorder polish | P3 | TCC Screen Recording permission onboarding (missing in code) **before** arrows; batch ops on recordings. Vector annotations (pen/arrows) → moved to 0.6.0. |

## Explicitly out of scope

- **Capptivo fork / egress hardening** — owner decision: keep user-installed
  sidecar + disclosure (as shipped in 0.4.0). Fork patch-set stays documented
  in `docs/release/ARCH-capptivo-fork-scope.md` for a possible later revisit.
- New recorder features beyond E.

## Order

**A fully → B → C → E.** B depends on A completely: `latest.json` is only valid
when all 4 platform assets exist with signatures.

> **2026-12-01:** A is running (assets uploading, unsigned alpha). **B and C are
> both blocked on owner-provided secrets**: the updater signing key (B) and the
> macOS Developer ID + Windows OV/EV certs (C) must land in the `release` CI
> environment before either can be implemented. Prep for both is done
> (`FORGE-w050bprep`, `FORGE-w050cprep`).

## Updater key — RESOLVED (critical)

- **Reuse the EXISTING keypair** (`keys/updater.key`, pubkey `507C2A9A…` already
  embedded in tauri.conf.json and shipped binaries). A fresh keypair would
  change the pubkey and permanently break auto-update verification for every
  installed client.
- Move the existing private key (+ password from Mac keychain) into CI secrets
  (`TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`) on a
  protected/self-hosted runner — owner action required (key lives on maintainer Mac).
- Policy update needed when implemented: `AGENTS.md` and `docs/DESIGN.md` §15
  currently say "key only on maintainer machine, never in CI" — must be revised
  together with the workflow change (trusted environment, not plain repo secrets).

## Exit criteria

- Release has: dmg (macOS aarch64) + deb + AppImage (Linux x86_64) + nsis exe,
  all Authenticode/Developer-ID signed, notarized macOS build.
- `latest.json` (+ `.sig`) published; in-app update verified end-to-end from
  0.4.0 → next on at least Windows and one of macOS/Linux.
- `check-bundle` variants pass on all platforms; CI green.

## Open questions

- ~~Version number: 0.5.0 vs 0.4.1~~ — **decided: 0.5.0** (C signing did not make
  it; shipped as unsigned alpha, signing is a follow-up release).
