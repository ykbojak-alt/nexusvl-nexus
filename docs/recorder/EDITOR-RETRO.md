# NexusVL Editor Epic — Retrospective

**Date:** 2026-12-02  
**Scope:** E0–E5 + E4/E4D editor epic (contract, headless export, cursor/zoom, annotations/captions, GPU compositor, export job/layout, live preview engine + desktop binding).  
**Outcome:** All phases complete; §13 parity GREEN; E4D DONE ACCEPT (CODEX-we4dreview PASS WITH NITS + ARCH self-accept). Remaining items are non-blocking 0.6.1 nits/polish.

## What worked

- **Spec -> accept checklist -> impl -> independent review -> nits pipeline.** Each phase had ARCH spec/accept artifacts, DEVIN impl, CODEX/ARCH review, and tracked nits. This kept scope explicit and made “done” auditable.
- **Read-only accept runs with explicit gates.** ARCH self-checks caught contract/parity gaps before overclaiming (e.g. E4 parity NOT GREEN until §13 same-path/evidence).
- **Evidence-first parity.** 7363579 fixed same-path by construction; fee4716 added self-producing evidence artifacts (`NEXUSVL_E4_EVIDENCE_DIR`, metrics+PNGs). This turned parity from argument into artifact.
- **Nit tracker as living control surface.** EDITOR-IMPLEMENTATION.md §5 gave one place for severity, owner, target release, and closure evidence.
- **Narrow PR/slice boundaries.** E4A-D and E4D1-3 split engine, desktop binding, and UI wiring into reviewable units.

## What broke / friction

- **Mount/integration gap.** Engine/UI pieces landed before full editor mount/wiring in some tracks (W-ED-MOUNT). Lesson: spec an explicit “mounted and reachable” acceptance gate for UI-facing phases.
- **main.rs / command registration collisions.** Tauri command registration and generated-handler wiring were easy to drift during parallel work. Lesson: keep command registration as a small, owned checklist item in every desktop slice; add compile/smoke gate.
- **i18n strict/blind spots.** Locale key splits, missing ru translations, orphan key exchanges, and `tAny` fallbacks slipped through. Lesson: add i18n key-diff/lint in CI or pre-accept; treat locale parity as a gate for user-visible strings.
- **Parity hot-path ambiguity.** Preview used Compositor trait while export hot path used `gpu_overlay::render_overlay` (E3B-N4/E4-N1). Same contract name was not enough; same hot path/evidence mattered. Lesson: parity gates must name path pair + inputs + artifact/tolerance.
- **Desktop binding lagged engine.** E4 engine was done but unusable until E4D commands/surface/pump/UI. Lesson: mark engine-complete vs product-complete separately in status docs.
- **Dirty worktree discipline.** captae-nexus had unrelated dirty/untracked files. Lesson: stage only scoped docs/code; never revert unrelated changes; call out dirty-tree risk in handoffs.

## Process rules for next epics

1. **Definition of done includes integration.** “Landed” != “reachable”. Require mount/command registration/UI entry smoke where applicable.
2. **Parity claims require artifacts.** For visual/runtime parity: named path pair, same inputs (`rev/t_ms/quality/canvas`), tolerance, capability-skip, and stored artifacts.
3. **Every accept checklist gets a nit owner+target.** No open nit without owner and release target (`0.6.0` / `0.6.1` / later).
4. **Separate engine, desktop, and UX acceptance.** Prevents engine-done being misread as user-done.
5. **i18n and command registration are first-class gates.** Add cheap automated checks for locale key parity and Tauri command registration.
6. **Keep reports reproducible.** Self-producing evidence dirs and explicit command matrices reduce “works on my machine” review loops.

## Suggested checklist template additions

- [ ] Mounted/reachable in product UI (or explicit “not mounted” caveat)
- [ ] Command registered in Tauri handler + invoke smoke
- [ ] i18n keys present in all locales / no orphan keys
- [ ] Parity artifact attached (path pair, tolerance, capability-skip)
- [ ] Nits recorded with owner + target release
- [ ] Dirty-tree note: unrelated files untouched
