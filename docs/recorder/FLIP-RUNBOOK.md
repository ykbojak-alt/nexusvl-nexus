# Recorder flip runbook — sidecar → native default

Goal: make the native recorder the default capture path on Windows and retire
the Capptivo sidecar dependency for new recordings. Drafted 2026-12-01 by ALICE;
execute only after `docs/recorder/FORGE-wrecgate.md` §7 shows 9/9.

## Preconditions (gate)

All items in `FORGE-wrecgate.md` §7 must be ✅, including the manual roy1 runs:

- [ ] R1 real-WGC smoke (done: 3/3 @76aa0cc, re-verify after R4-FIXES)
- [ ] R2 area picker + mic real recording in the app
- [ ] R2 permission snapshot UI flow (grant/deny/recovery) in the app
- [ ] R4-FIXES landed + CODEX R4-VERIFY PASS
- [ ] i18n strict, tsc, cargo tests green at flip commit

## What "flip" means concretely

1. `recorder_enabled` default: `crates/nexusvl-core/src/config.rs:245`
   (`false` → `true` on Windows; keep `false` on macOS/Linux until their
   backends land — gate by `cfg!(windows)` or runtime platform check).
2. `recorder_native.rs`: native becomes preferred path unconditionally when
   `native-recorder` feature is compiled in; sidecar stays as **fallback**
   when native start returns a structured unsupported error (not on user
   cancel/permission denial).
3. Feature flags: decide whether `native-recorder` becomes a default feature
   of `nexusvl-desktop` for Windows release builds (currently opt-in).
4. Sidecar: keep Capptivo bundle for one release as fallback + for
   macOS/Linux; removal is a separate later decision (licenses/notices stay).

## Verification after flip

- Fresh profile (`CAPTAE_HOME=<test>`): Record page → native sources listed,
  record 30s with mic+system audio → `Recordings/projects/<id>/` layout,
  ffprobe A/V durations within ±100ms, cursor.json present.
- Kill app mid-recording → restart → project still listed, no orphan ffmpeg.
- Deny mic permission → structured error + recovery action shown.
- Sidecar fallback: rename/break native path → recording still works via
  sidecar (or explicit unsupported state, whichever the design chose).

## Rollback

`recorder_enabled=false` in settings (per-user) or revert the default commit.
No data migration — project dirs and flat sidecar files coexist; library
reads both (`project_index` + flat scan).

## Post-flip (not blockers)

- macOS SCK/scap + Linux portal/PipeWire backends (hardware needed)
- Editor epic E0–E5 (`ARCH-wrece0spec.md` + `ARCH-wreceditor.md`)
- Cursor click events (R3.1), live-FX engine (0.6+)
- 31 permission strings i18n apply (FORGE draft pending SPARK UI settle)
