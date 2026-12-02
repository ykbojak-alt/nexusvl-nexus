# Screen recording guide

A complete guide to NexusVL's native recorder: from enabling it to a finished recording in
the Library. For known limitations see [RECORDER-LIMITATIONS.md](RECORDER-LIMITATIONS.md);
for plans see [ROADMAP-RECORDER.md](ROADMAP-RECORDER.md).

> **Status:** the native recorder runs **on Windows only** (capture via WGC —
> Windows.Graphics.Capture). On macOS and Linux the recorder is not available yet and
> stays off. 0.5.0 builds are an **unsigned alpha** (see §6).

## 1. On and off

- **On Windows the recorder is on by default** — no need to enable anything.
- **Turn it off** in **Settings → Screen recording**: switch the toggle off. This is a
  per-user choice: a saved value overrides the default, and the recorder stays away until
  you turn it back on.
- On first use some Windows systems may ask for **Windows permission** to record the screen
  and/or microphone — see §3.

## 2. Recording: the full loop on the Record page

Open the **Record** page from the sidebar.

### 2.1 What to record: a display, a window, or an area

In the **Capture** block pick the source:

- **Primary display / Second display** — a whole screen (primary or second monitor).
- **Full display** — the full screen of the chosen display.
- **Window** — a single window.
- **Custom area** — a user-defined rectangle.

For **Custom area** click **Pick area…** — a full-screen overlay opens:

- drag on empty space to **select** a new area;
- drag inside the selection to **move** it;
- grab a corner to **resize**;
- **Esc** cancels, **Enter** confirms (**Use this area**).

In the overlay you can pick which **Display** to select on (the main one is marked
**Primary**) and see the area size in DIP pixels (with a **Scale** factor when it isn't 1).
The area is cropped straight from the chosen screen — only that rectangle is recorded.

### 2.2 Audio and camera

- **Microphone** — the "Record system audio and your voice" toggle: records **system audio**
  (loopback) **and** your microphone into one track.
- **Camera** — the "Overlay a camera preview in the corner" toggle: a camera PiP preview is
  shown over the recording (in a corner). The camera is recorded as a separate track and
  normalized into the project.
- **Frame rate** — 24 / 30 / 60 fps. Higher is smoother, the file is larger. Default 30.

### 2.3 Record, pause, stop

- **Start** (or the hotkey **Ctrl/Cmd+Shift+R**) — begin recording.
- While recording a **live preview** opens with a timer, format, and
  "Microphone on/off · Camera on/off" status. The camera appears in the PiP (if enabled).
- The floating control bar stays **above other windows**; it has **Pause/Resume**,
  **Annotate** (add an annotation), and **Stop**.
- **Ctrl/Cmd+Shift+R** again also stops recording.
- After **Stop** the recording is saved as a project and appears in the Library (see §4).
- The **Delete** hotkey removes the selected annotation on the page.

### 2.4 Annotations

While recording via **Annotate**, and afterwards in the editor, you can place **text and
rectangle** annotations over the video (on a timeline). On export they are burned into the
video (an ASS overlay through ffmpeg). Vector marks (pen/arrows) are not supported yet —
text/boxes only.

**Annotations panel on the editor page** (`#/editor/:projectId`) — a full UI annotation
editor over the video:

- **Drawing on the canvas:** a transparent **overlay layer** (`cp-editor-canvas-overlay`)
  sits over the preview. A **Text / Box** type switch:
  - **Box** — drag on the video → a rectangle appears (normalized 0–1 coords, yellow
    `#FFD400`, 3 px stroke, no fill);
  - **Text** — click a point, type the text into the field → a text box at that spot.
- **Time binding:** a new annotation has **Start** and **End** (seconds; empty `End` = to the
  end of the clip). Annotations are shown on the preview when `playhead` falls in their
  `[Start, End]` range (**playback sync** — `playheadMs` tracks video time / the seek bar,
  `activeAnnotations` are filtered by it).
- **Edit/delete:** clicking an annotation on the canvas selects it; a double click loads it
  into the form for editing; a delete button (with a "Delete this annotation?" confirm).
  The list is saved via `recorder_project_annotations_save`.
- **List** of the project's annotations — in a side panel (start/end/kind, select, delete).

> Status: the canvas editor + playback sync + edit/delete are **in `master`** (`f689a14`
> panel, `731aea4` canvas drawing and sync). Export integration is **also in `master`**
> (`d5ad410`, W-ED-ANNOTATED-EXPORT): the **Include annotations** checkbox on the export panel
> passes `include_annotations` to the `editor_export` command, which sets
> `doc.tracks.annotations.enabled = true/false`; when `true` the engine reads `annotations.json`
> from the project itself and burns them in (ASS path / GPU when the feature is on).

## 3. Permissions

At the bottom of the Record page is the **Permissions** panel — for each permission kind it
shows the state and, when needed, a recovery button.

Permission kinds: **Screen capture**, **Microphone**, **Camera**, **Source picker consent**.

States:

| State | Meaning |
|---|---|
| **Granted** | All good, you can record. |
| **Denied** | Access is blocked — allow it in the OS settings. |
| **Not determined** | The permission hasn't been granted yet — you can request it. |
| **Restricted** | Limited by system policy. |
| **Not applicable** | Not required for this platform/setting. |
| **Unknown** | The state couldn't be determined. |

Recovery buttons (as relevant): **Request permission**, **Open settings** (open the system
settings), **Relaunch** (restart NexusVL — needed after granting some permissions),
**Reselect source** (pick the source again).

If a permission is missing when recording starts, a clear error appears with a hint — e.g.
"Permission was denied. Open settings to enable camera/mic?" — and the button opens the
right OS settings screen.

## 4. Library: projects vs flat recordings

Recordings show up in the **Library** under the **Recordings** filter. NexusVL stores
recordings two ways:

- **Project** — a native 0.5.0 recorder recording. It's a folder
  `…/Recordings/projects/<id>/` with its own manifest and track files (see §5). Projects are
  what you can edit (timeline, annotations) and export.
- **Flat recording** — a single video file (e.g. imported from the auto-import folder or
  from an external recorder). It lives as an ordinary file; its annotations are kept
  alongside in the legacy format.

Batch operations over recordings (multi-select in the Library): **export subtitled**, **burn
annotations**, **delete** — to the system Trash (video + sidecar files) or "remove from
library" (the file on disk stays).

## 5. What's inside a recording project

Project folder: `…/Recordings/projects/<id>/`:

| File | What it is |
|---|---|
| `project.json` | Project manifest (user data: source, timeline, editor state), `schemaVersion=1`. |
| `meta.json` | Volatile capture/encode stats (duration, sizes, encoder, audio). |
| `screen.mp4` | Screen video (fragmented H.264 MP4, crash-resilient). |
| `camera.mp4` | *(optional)* Normalized H.264 faststart camera track. |
| `cursor.json` | *(optional)* Cursor track — 60 Hz positions in normalized 0..1 coordinates, for future cursor/zoom rendering. |
| `annotations.json` | *(optional)* Timeline annotations in normalized coordinates (document version 1). |
| `captions.json` + `captions.srt` | *(after Transcribe)* Subtitles from local speech recognition: cues in JSON (version 1) and the same text in SRT (see §8). |

All JSON writes are atomic (temp file + rename). Flat recordings don't have these
structures — just the video file (plus legacy annotations alongside).

## 6. Known limitations

1. **Windows only.** Native capture is implemented for Windows (WGC). The macOS
   (ScreenCaptureKit) and Linux (xdg-desktop-portal) backends are designed but **not
   shipped** in this version — the recorder is off there.
2. **Unsigned alpha.** 0.5.0 builds have no code signing: on first launch Windows shows a
   SmartScreen warning (macOS — Gatekeeper). Code signing is a later release.
3. **WGC doesn't work headless.** Capture needs an active interactive desktop session with
   a GPU compositor — on headless sessions, RDP without an active desktop, etc., recording
   won't start. This is by design (a Windows.Graphics.Capture limitation).
4. **Camera** in the MVP is a web preview (`getUserMedia`) plus a separate track; native
   MediaFoundation/AVFoundation is for later versions.
5. **Editor/export** is MVP (trim/cut/annotations, ASS burn-in). The full GPU editor is a
   separate epic (see [ROADMAP-EDITOR.md](ROADMAP-EDITOR.md)).

## 7. Troubleshooting

| Symptom | Cause and what to do |
|---|---|
| **"Permission denied" / error on start** | Screen or mic/camera access is blocked. Use **Open settings** from the message/Permissions panel, allow access for NexusVL, and **Relaunch** if needed. |
| **"Recorder unavailable"** | The recorder can't start on this system: not Windows (no backend there), no interactive WGC session (headless/RDP), or the capture backend isn't compiled into this build. Check the platform and an active desktop. |
| **Blank/grey preview while recording** | The preview "scene" on the page is a static placeholder (a gradient); it does **not** mirror your screen live, and on the **dark theme** it looks dark blue/grey. That's normal — the recording is still running. Go by the timer and the recording indicator; the result is in the Library after Stop. |
| **Camera doesn't show** | The PiP shows "Camera unavailable" if the camera isn't found/taken by another app or there's no camera permission. Check the permission (Permissions panel) and whether the device is in use. |
| **Microphone is silent** | Check "Microphone on" in the recording header and the system input; microphone permission is in the Permissions panel. |

## 8. Transcribe

Any recording project can be transcribed locally into subtitles and a transcript — audio
is never uploaded (the same faster-whisper engine as "speech to text" in the Library).

- **Where:** on the **project editor page** (Library → project → open, route
  `#/editor/:projectId`), a **Transcribe project** button at the bottom (after the first
  run it becomes **Transcribe again**).
- **What happens:** NexusVL takes the project's `screen.mp4`, runs local speech
  recognition, and writes two files next to it:
  - **`captions.json`** — cues (version 1, language, model, `created_at`) for the
    renderer/editor;
  - **`captions.srt`** — the same text in standard SRT.
  The text is also stored in the linked Library item's `transcript` field, so it is
  searchable together with subtitles.
- **Language:** automatic; a language code (`lang`) can be set when needed.
- **No speech:** if recognition finds no speech, an error is shown ("Speech recognition
  found no speech in this recording") and nothing is written.
- **Status:** runs as a tracked task (progress through the common task channel); a
  "Transcribe completed" notification follows.

> The subtitles (`captions.srt`) can be **burned into the video** on export through the
> editor engine (see [ROADMAP-EDITOR.md](ROADMAP-EDITOR.md)).

> **Text to speech (TTS)** — the reverse task (speak text aloud) — is configured in
> **Settings → Text-to-speech** through Fish Audio with your own key; it is not part of
> screen recording, see the README ("Text to speech (Fish Audio)" section).

## See also

- [PLAYER-GUIDE.en.md](PLAYER-GUIDE.en.md) — the built-in player: playback, trim, audio, silence removal.
- [RECORDER-LIMITATIONS.md](RECORDER-LIMITATIONS.md) — the full limitations list.
- [ROADMAP-RECORDER.md](ROADMAP-RECORDER.md) — recorder status and plans.
- [ROADMAP-EDITOR.md](ROADMAP-EDITOR.md) — editor/export engine (E0–E5).
