# ADR-E0-002 — Export truth

**Status:** accepted (W-ED-E0-IMPL)

The ffmpeg/engine export output is the source of truth for what the user
gets. The webview/preview rendering (E4) is an approximation for editing
responsiveness and is NEVER used as export truth. Every `ExportReport`
carries `document_rev` + `backend` so preview/export parity (E4) is
measurable, not assumed.
