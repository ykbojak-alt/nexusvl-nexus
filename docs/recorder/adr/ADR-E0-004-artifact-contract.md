# ADR-E0-004 — Artifact contract

**Status:** accepted (W-ED-E0-IMPL)

`contract.rs` resolves R4 project dirs (`project.json` schemaVersion=1 +
`screen.mp4`/`camera.mp4`/`cursor.json`/`annotations.json`/`meta.json`)
into absolute paths and parses artifacts through `nexusvl-recorder`'s
public serde types only. Missing *optional* artifacts warn and disable
their track; missing *required* ones are errors. Legacy top-level
annotation arrays (pre-normalized pixel-space docs) are detected
deliberately and ignored with a clear warning.
