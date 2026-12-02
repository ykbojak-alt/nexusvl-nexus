# NexusVL Recorder 0.6.1 / 0.7.0 — Draft roadmap

**Date:** 2026-12-02  
**Status:** DRAFT (planning input, not a release commitment)  
**Baseline:** 0.6.0 editor epic complete (E0-E5 + E4 engine + E4D desktop, §13 parity GREEN, CODEX-we4dreview PASS WITH NITS + ARCH self-accept). See `docs/recorder/EDITOR-EPIC-STATUS.md` and `docs/recorder/EDITOR-IMPLEMENTATION.md`.

## 1. Open questions for owner (decision gates)

| Question | Current state | Why it matters | Decision needed |
|---|---|---|---|
| **E3-B GPU enable in release build** | E3-B code landed (`480e109/35b7e18`), but `wgpu`/`glyphon` are **off by default**; 0.6.0 ships ASS fallback. License runbook ready: `docs/Licenses-E3B-ENABLE.md` (~+80 crates, permissive audit done, notices draft staged in HTML comment). | Enables GPU overlay compositor in release; changes dependency/license footprint and build size/time. | Enable in 0.6.1? If yes: wire feature, run `cargo tree` verification, regenerate licenses/notices, re-verify CI/release packaging. |
| **Native preview surface enable (`preview` feature)** | Desktop E4D native wgpu preview path is behind `preview` cargo feature (off by default, no default-build regression). Bitmap fallback is debug-only; native path presents in separate OS window. | Determines whether users get native GPU preview by default or opt-in/debug-only. | Ship `preview` enabled by default in 0.6.1, opt-in, or 0.7.0? Requires Windows smoke on real window, GPU capability matrix, fallback UX. |
| **Signed `latest.json` / updater E2E** | 0.5.0 carry-over: auto-update dead without signed `latest.json`. Updater key must be reused (not rotated); needs CI secrets. macOS Developer ID + notarization and Windows Authenticode also pending owner secrets/certs. | Required for trustworthy auto-update and signed distribution. | Provide secrets/certs and schedule B+C before 0.6.1 tag, or ship unsigned alpha again? |

## 2. Engineering backlog (grounded)

### 2.1 Open nits from `docs/recorder/EDITOR-IMPLEMENTATION.md` §5

| ID | Sev | Target | Owner | Summary |
|---|---:|---:|---|---|
| N3 | LOW | 0.6.1 | DEVIN | `layoutTemplate -> camera` residual doc/edge-case verification after 698a544. |
| N4 | LOW | 0.6.1 | DEVIN | `CanvasLayoutTransform` not fully routed through all ffmpeg export paths. |
| N6 | LOW | 0.6.1 | DEVIN | e2e `#[ignore]` can mask missing ffmpeg; explicit panic/skip reason. |
| N7 | LOW | 0.6.1 | DEVIN/docs | `document.rs` comment FNV-1a/64 vs SHA-256 impl. |
| N8 | LOW | 0.6.1 | DEVIN | `headless` feature declared but not cfg-gated/documented. |
| N9 | LOW | 0.6.1 | DEVIN/docs | E0 handoff/report inaccuracies cleanup. |
| D1 | HIGH(full E5) | 0.6.1 | DEVIN | C3 layoutTemplate precedence residual verification/polish after 698a544. |
| D2 | HIGH(full E5) | 0.6.1 | DEVIN | Social aspect/safe layouts residual verification/polish after 698a544. |
| D3 | MED | 0.6.1 | DEVIN | ExportReport `jobId`, `screen-fit` vs `screen-center` naming, `RenderReport` alias compatibility. |
| D4 | MED | 0.6.1 | DEVIN/SPARK | 500ms/N-frame export progress cadence explicit enforcement. |
| D5 | MED | 0.6.1 | DEVIN | Pinned known-good encoder not implemented; re-probes. |
| D6 | LOW | 0.6.1 | DEVIN | Structured export failure report/stage/stderrTail. |
| D8 | LOW | 0.6.1 | DEVIN | `THUMB_TIMEOUT` dead_code/unused; implement or remove. |
| E5L-N4 | MED | 0.6.1 | CODEX | Runtime cargo/cli/ffmpeg-gated evidence for E5-layout final accept. |
| E4D-N2 | LOW | 0.6.1 | SPARK/DEVIN | Native preview separate OS window/bitmap debug-only UX documentation. |
| E4D-N3 | LOW | 0.6.1 | DEVIN/SPARK | Umbrella desktop tests/polish; split into E4D-N4..N10. |
| E4D-N4 | MED | 0.6.1 | DEVIN | Pump lock/ordering contention/race hardening + regression test. |
| E4D-N5 | MED | 0.6.1 | DEVIN | `editor_preview_*` command lifecycle automated desktop tests. |
| E4D-N6 | LOW | 0.6.1 | DEVIN | Preview command args naming/shape normalization. |
| E4D-N7 | LOW | 0.6.1 | DEVIN/SPARK | Preview event/time_updated debounce tuning. |
| E4D-N8 | LOW | 0.6.1 | SPARK | PreviewPanel a11y pass. |
| E4D-N9 | LOW | 0.6.1 | DEVIN | `_dpi` ignored; HiDPI/scale-aware resize. |
| E4D-N10 | LOW | 0.6.1 | DEVIN | `EXPORT_PRESETS` / preview-export preset alignment. |

### 2.2 Platform / recorder backend backlog

- **macOS recorder backend** — native capture backend parity (screen/window/camera/mic, permissions, capture contract). Currently Windows-first recorder maturity; macOS remains backlog.
- **Linux recorder backend** — PipeWire/portal/X11/Wayland capture parity and packaging constraints. Backlog after Windows/macOS stabilization.
- **E4D native surface smoke on real window** — manual/CI-gated smoke on real Windows desktop window (attach, resize/DPI, close/reopen, Outdated/Lost recovery, no leaks), then macOS/Linux when preview feature is enabled there.

### 2.3 Release/packaging follow-ups

- Complete 0.6.0 release procedure if not yet tagged: CI 3 platforms, version bump 0.5.0→0.6.0 manifests + Cargo.lock, manual Windows smoke (see `docs/RELEASE-CHECKLIST-0.6.0.md`).
- If owner provides secrets: signed `latest.json`, updater key reuse in CI, macOS notarization, Windows Authenticode.

## 3. Proposed split: 0.6.1 vs 0.7.0

### 0.6.1 (stabilize + opt-in enablement)

- Close/verify open nit tracker items targeted 0.6.1, especially E5L-N4 runtime evidence and E4D-N4/N5/N9.
- E4D real-window smoke matrix (Windows first) and preview UX polish (N2/N7/N8).
- Decide/execute E3-B GPU enablement *only if* owner approves dependency/license footprint; follow `docs/Licenses-E3B-ENABLE.md`.
- Decide native preview default: keep opt-in `preview` feature or enable by default after smoke.
- Export/job polish: D3-D6/D8, encoder pinning decision, progress cadence.
- Docs cleanup: N6-N9, E4D UX note, release checklist updates.

### 0.7.0 (platform/backend expansion)

- macOS recorder backend parity (native capture + permissions + smoke).
- Linux recorder backend parity (PipeWire/portal constraints, packaging).
- Native preview cross-platform parity (macOS/Linux surface/pump/smoke).
- Consider E3-B GPU default-on after 0.6.1 soak, if not enabled earlier.
- Larger editor UX work beyond nits: embedded preview surface (if separate-window UX remains limiting), richer layout/preset UI, broader export QA matrix.

## 4. Exit signals

### 0.6.1 ready
- Open 0.6.1 nits closed or explicitly deferred with owner sign-off.
- E5L-N4 runtime evidence captured.
- E4D native preview smoke passed on real Windows window; no leaks/regressions.
- Owner decisions recorded for GPU enable, preview default, signing/updater.

### 0.7.0 ready
- macOS/Linux recorder backends meet parity contract or have explicit documented limits.
- Cross-platform preview smoke green.
- Signed update path validated E2E on supported platforms.
