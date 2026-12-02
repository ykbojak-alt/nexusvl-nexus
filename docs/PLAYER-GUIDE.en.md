# Player guide (watch and edit)

A complete guide to NexusVL's built-in player: playback, speed and sound, precise trim,
audio replacement, audio-only extraction, and automatic silence removal. Everything runs
locally through ffmpeg; results are saved as a **new asset** in the Library.

> **Status:** the player screen is part of `master` (`#/player?asset=ID`); this is MVP
> editing layered on the player. The full GPU editor is a separate epic (see
> [ROADMAP-EDITOR.md](ROADMAP-EDITOR.md)).

## 1. Opening the player

- **Library → asset card → "Open in player"** (the triangle button in the info panel).
  This opens the page `#/player?asset=<id>`.
- From the **recording editor** there is also a button to open the linked video in the
  player.

The player works with any Library asset that has a video or audio track.

## 2. Playback

- **Play/Pause** — the big button in the middle of the control bar.
- **Seeking**: the slider bar (drag) plus the **‹5s / 5s›** buttons (Backward/Forward 5s).
- **Mute / Volume**: the speaker button (mute) and a 0–1 volume slider (at `0` it mutes
  automatically).
- **Speed**: **0.5× / 0.75× / 1× / 1.25× / 1.5× / 2×**.
- **Fullscreen**: expand the video to the whole screen (and back).
- The time code shows the current position and the duration (`MM:SS / MM:SS`).
- If the source is unavailable you get "Video source unavailable" instead of the video,
  and a playback error shows a clear message ("Playback error").

### Audio assets: a dedicated UI (no video element)
When the asset is **audio only** (`asset.type === "audio"`), the player shows a special
audio interface instead of a `<video>`:

- A **full-width waveform** with a **playhead**; clicking the waveform seeks (by click
  position).
- A large **Play/Pause** button, a `current / duration` time display, **‹5s / 5s›** buttons,
  mute + volume slider, and the speed selector (0.5×–2×).
- There is no video element at all — the waveform *is* the player's "picture".

### Keyboard shortcuts
Active when focus is not in an input (`input`/`textarea`/`select`):

| Key | Action |
|---|---|
| **Space** | Play / Pause |
| **← / →** | Seek −5 s / +5 s |
| **↑ / ↓** | Volume +0.1 / −0.1 |
| **[ / ]** | Speed −0.25× / +0.25× (clamped to 0.5×–2×) |

## 3. Trim: In/Out → a new asset

Open the **Trim & Cut** panel (the expand button at its header — **Show trim / Hide trim**).

- On the timeline ruler, a click sets **In** (start); a click with **Shift** sets **Out**
  (end); above the ruler you see **In**, **Out** and **Duration** (the selection length).
- **Trim option checkboxes** (in the panel under the range):
  - **Remove audio track** — cut the range **without sound** (no audio track is written to
    the result; `TrimOpts.mute`). The original is untouched. **Shown only for video assets** —
    an audio asset has no such checkbox (it has no video anyway).
  - **Precise cut** — frame-accurate trim with re-encoding (**on by default**). Uncheck it
    to cut at keyframes (faster, but the start may come a little early).
- Press **Trim (new asset)** — a **new** video asset is created from the chosen range (the
  original is untouched).
- When it finishes you get "Trim completed · Created new asset", and NexusVL opens the new
  asset in the Library.

> Trimming does **not** overwrite the source — the original stays as it is.

### Waveform and silence bands on the ruler
The same Trim & Cut ruler draws a **sound waveform** (≈200 peaks, the `library_waveform`
command) to pick In/Out precisely by speech. Over it are the **pauses** (dark bands) and
**keep-ranges** (light) found by the silence autoscan (see §5) — so you can see what
**Remove silences** will cut.

## 4. Audio

### 4.1 Replace the audio track
- The **Replace audio…** button (sparkle icon in the bar) — pick an audio file
  (mp3/m4a/aac/wav/flac/ogg/opus/aiff/…).
- A **Replace audio ({file})** button then appears in the Trim & Cut panel — it applies
  the chosen file as a new audio track to the selected range (`task_trim` with
  `replace_audio`). The result is a **new asset**.
- If the replacement is shorter than the clip, silence is added at the end (`apad`).

### 4.2 Audio only (m4a)
- The **Save audio only** button — extracts the sound into **`.m4a`** (AAC 256 kbps, video
  dropped, `-vn`) and saves it as a **new asset** ("Audio saved · Created new asset"),
  then opens it.
- Handy when you only need the voice/sound from a screen recording.

### 4.3 Mute and "no sound"
- The speaker button mutes **playback** in the player (player only — the file is not
  changed; at volume `0` it mutes automatically). The waveform dims together with the
  sound.
- **A silent video on output** — the **Remove audio track** checkbox in the Trim & Cut
  panel (see §3): the trimmed fragment is saved without an audio track (`TrimOpts.mute`);
  the source is untouched.
- If you need only the sound (no video) — **Save audio only** (see 4.2).

## 5. Automatic silence removal (silence scan → keep ranges)

The player can find pauses and cut them in **one ffmpeg pass**:

1. When an asset opens, silence is scanned automatically; at the bottom are the **Re-scan
   silences** button and a **pad** field (seconds, default **0.4**, 0–5).
   - Silence detection: threshold **−35 dB**, minimum pause length **0.5 s**.
   - **keep ranges** are the non-silent parts widened by `pad` on each side; a pause
     shorter than `2×pad` merges neighbouring speech (see below).
2. The ruler shows the found **pauses** (dark) and **keep ranges** (light).
3. The **Remove silences ({n})** button (`task_cut_ranges`) cuts all pauses at once — a
   **new asset** made of the concatenated keep ranges ("Cut completed · Created new
   asset").
- A notice after the scan: "Silence scan complete · Found {n} keep ranges".

> **pad** is how many seconds to keep around speech. Larger `pad` → more "air" around
> phrases; too large → it merges short pauses. Adjust and rescan. The scan runs both when an
> asset opens and on the **Re-scan silences** button (after changing `pad`).

## 5a. Annotations panel (on the editor page)

On the **project editor page** (`#/editor/:projectId`) there is an **Annotations** panel —
edit text annotations over the video:

- list the project's annotations; **add/edit** with a text field and **Start/End** (in
  seconds), save (`recorder_project_annotations_save`) and delete;
- annotations are drawn on the preview; on **export** they are burned in via ASS (E3-A).
  Vector (pen/arrows) annotations are not supported yet — text/box only.

(This is editor UI, not player; mentioned for orientation — where to edit annotations.)

## 5b. How the player gets the file (asset protocol / media_src)

The player and Library read local files as follows:

- **macOS / Windows** (and any non-Linux): via the **asset protocol** —
  `convertFileSrc(path)` (`fileSrc` in `bridge.ts`) turns the path into a URL the webview
  plays directly.
- **Linux** (WebKitGTK/GStreamer cannot read asset-protocol URLs → "FormatError"): the small
  local **`media_src`** service serves the file at `http://127.0.0.1:<port>/<token>/<id>`
  (Range support for seeking; a path outside the allowed scope → 404).
- External `http(s)://` sources are used as-is.

So "on Linux+desktop — via `media_src`, elsewhere — directly via the asset protocol" is
exactly the behaviour you see when opening an asset in the player.

## 5c. Frame snapshot, split and A→B loop

In the player's control panel (next to Replace audio / Save audio only) there are frame
and loop buttons — all act on the **current playhead position** `currentTime`.

- **Save frame** — saves the **current frame** as a new image asset (`library_snapshot`,
  `timeMs`). The result is a new Library item ("Snapshot saved · Created new asset"),
  opened in the Library.
- **Split at playhead** — splits the video into **two new assets** at the playhead
  (`task_split`). The button is **disabled** while playing and when the playhead is within
  **1 s** of the start or end (nothing to cut at the edges). The result is "Split completed ·
  Created two new assets"; the original is untouched.
- **AB-loop A→B** — loops the segment between points **A** and **B** during playback (the
  badge toggles between **AB-loop on** and **AB-loop A→B**).
  - **Set loop A** and **Set loop B** set points A and B at the current position. By default
    (first toggle on) A = clip start, B = clip end (the whole clip). B can only be set after
    A; while the loop is on the A/B buttons are disabled — turn the loop off first.
  - When playback reaches B it jumps back to A (the loop).

> **Sources:** snapshot/split/AB-loop are video-oriented. The loop length must be positive
> (A before B); otherwise — "Invalid loop point".

## 6. What you get out

Every operation creates a **new asset** — the source is not overwritten:
- Trim → a new video asset of the chosen range;
- Replace audio → a new video asset with a swapped audio track;
- Save audio only → a new `.m4a` (sound only);
- Save frame → a new image asset (the current position's frame);
- Split at playhead → **two** new assets (a cut at the playhead);
- Remove silences → a new video asset without pauses.

New assets appear in the Library straight away with a clear name (e.g. "Cut of
<title>").

## 7. Known limitations

1. **MVP editing** — trim/audio/silence/split go through ffmpeg, with no preview of the result
   before saving (the result shows up in the Library as a new asset).
2. **Silence scanning** uses fixed detection parameters (−35 dB / 0.5 s); only `pad` is
   adjustable. The waveform is approximate (≈200 peaks), not an exact oscillogram.
3. **Fullscreen** depends on the webview engine's support (Tauri).
4. **Replace audio** shorter than the clip is padded with silence at the end (no
   stretching/looping).
5. Every edit writes a **new file** (temporary double disk usage until the original is
   deleted).
6. **Precise cut** re-encodes video (slower); without it the cut is at keyframes (edges may
   be inexact). **Remove audio track** removes sound only from the new fragment; the source
   keeps its audio.
7. **Vector annotations** (pen/arrows) are not supported on export — text/box only; the
   annotations panel is basic.

## 8. Troubleshooting

| Symptom | Cause and what to do |
|---|---|
| **"Video source unavailable"** | The file was moved/deleted or the path is unreachable. Check the asset is present (Library → "Show the original"). |
| **"Couldn't play this video"** | The codec isn't supported by the webview engine. Convert the asset to MP4/H.264 in the Library and open it again. |
| **Trim is disabled** | **Out ≤ In** — pick a range where the end is after the start. |
| **"Remove silences" is disabled** | No keep ranges (no silence found or not scanned yet) — press **Re-scan silences**. |
| **Waveform doesn't show** | `library_waveform` unavailable / file has no audio — trim and silence still work, the waveform just isn't drawn. |
| **Trimmed fragment came out silent** | The **Remove audio track** checkbox is ticked in Trim & Cut — uncheck it to keep the track. |
| **"Couldn't save audio" / "Couldn't trim"** | ffmpeg is missing (build without tools) or the file is busy. Check dependencies (Settings → tools) and retry. |

## See also

- [RECORDER-GUIDE.en.md](RECORDER-GUIDE.en.md) — screen recording and recording projects.
- [ROADMAP-EDITOR.md](ROADMAP-EDITOR.md) — editor/export engine (E0–E5).
- [RECORDER-LIMITATIONS.md](RECORDER-LIMITATIONS.md) — recorder limitations.
