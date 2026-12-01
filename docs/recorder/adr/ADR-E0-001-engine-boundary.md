# ADR-E0-001 — Engine boundary

**Status:** accepted (W-ED-E0-IMPL)
**Context:** editor epic adds render/export on top of the R4 recorder.

The editor engine lives in its own crate, `crates/nexusvl-editor-engine`.
`nexusvl-recorder` owns capture/recording and artifact *formats* (public
serde types in `project.rs`); `nexusvl-editor-engine` owns document schema,
project compatibility and export/render. No crate calls the other's
runtime internals — only public serde types and files.

**Consequences:** engine can be driven headless (`nexusvl-render` CLI)
without the recorder running; recorder stays free of render deps
(no wgpu/glyphon in its dependency tree).
