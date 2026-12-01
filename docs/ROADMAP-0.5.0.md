# NexusVL 0.5.0 — Roadmap: platforms, trust, auto-update

Status: planned (scope locked with owner 2026-12-01).
Theme: **no new features** — ship 0.4.0 recorder to all platforms, make in-app
updates actually work, and sign everything.

## Scope (owner decisions)

| # | Item | Priority | Notes |
|---|---|---|---|
| A | Platform assets: macOS aarch64 `.dmg` + Linux x64 `.deb`/`.AppImage` in the release | P1 | Workflows already build them (`release-macos.yml`, `release-winlinux.yml`); need maintainer-run or dispatched builds + asset upload. Runbooks: `reports/ARCH-macos-runbook.md`, `reports/ARCH-linux-runbook.md`. |
| B | Signed `latest.json` + updater E2E (Win/Linux/macOS) | P1 | Updater is configured (`releases/latest/latest.json`, `requireSignedVersion: true`) but 0.4.0 shipped without it → auto-update dead. Needs updater key in **CI secrets** (owner decision) + workflow that signs all 4 platform bundles and publishes `latest.json`. Reference: `reports/ARCH-wupatersign.md` (latest.json must contain darwin-aarch64-app, windows-x86_64-nsis, linux-x86_64-appimage, linux-x86_64-deb). |
| C | Code signing: Windows Authenticode + macOS Developer ID + notarization | P2 | Owner confirmed both certificates exist + Mac runner available. Windows: pick cert type (OV vs Azure Artifact Signing ~$9.99/mo, see `reports/ARCH-wsigning.md`). Notarization via `notarytool` per macOS runbook. |
| E | Recorder polish (P3, fill gaps) | P3 | TCC Screen Recording permission onboarding (macOS), batch ops on recordings, vector annotations (pen/arrows) — last one is large, candidate to slip to 0.6.0. |

## Explicitly out of scope

- **Capptivo fork / egress hardening** — owner decision: keep user-installed
  sidecar + disclosure (as shipped in 0.4.0). Fork patch-set remains documented
  in `reports/ARCH-capptivo-fork-scope.md` for a possible later revisit.
- New recorder features beyond E.

## Order

A → B → C → E. A and B unblock each other partially (latest.json needs all
platform assets to be valid for every client).

## Exit criteria

- Release 0.5.0 (or 0.4.1 if scoped down) has: dmg + deb + AppImage + nsis exe,
  all Authenticode/Developer-ID signed, notarized macOS build.
- `latest.json` (+ `.sig`) published; in-app update verified end-to-end from
  0.4.0 → next on at least Windows and one of macOS/Linux.
- `check-bundle` variants pass on all platforms; CI green.

## Open questions

- Windows cert type: existing OV/EV cert vs Azure Artifact Signing (cheaper,
  eligibility-gated) — confirm what the owner actually has.
- Updater key: generate fresh `keys/updater.key` for CI, or move existing Mac
  keypair into secrets? (Tauri updater keys are per-keypair; pubkey in
  `tauri.conf.json` must match.)
- Version number: 0.5.0 vs 0.4.1 — depends on whether C (signing) makes it.
