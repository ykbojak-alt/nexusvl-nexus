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

## 3. Trim: In/Out → a new asset

Open the **Trim & Cut** panel (the expand button at its header — **Show trim / Hide trim**).

- On the timeline ruler, a click sets **In** (start); a click with **Shift** sets **Out**
  (end); above the ruler you see **In**, **Out** and **Duration** (the selection length).
- Press **Trim (new asset)** — a **new** video asset is created from the chosen range (the
  original is untouched). Options: `start`, `end`, `mute`, `precise` (frame-accurate trim
  that re-encodes; without it the cut is at keyframes and the start may come a little
  early).
- When it finishes you get "Trim completed · Created new asset", and NexusVL opens the new
  asset in the Library.

> Trimming does **not** overwrite the source — the original stays as it is.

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

### 4.3 Mute
- The speaker button mutes **playback** in the player (player only — the file is not
  changed; at volume `0` it mutes automatically).
- A "video without sound" option exists only at the trim API level (`TrimOpts.mute`); the
  player UI has no separate mute-on-trim button — from the player you can get "audio only"
  (see 4.2), or prepare a silent video in the Library.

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
> phrases; too large → it merges short pauses. Adjust and rescan.

## 6. What you get out

Every operation creates a **new asset** — the source is not overwritten:
- Trim → a new video asset of the chosen range;
- Replace audio → a new video asset with a swapped audio track;
- Save audio only → a new `.m4a` (sound only);
- Remove silences → a new video asset without pauses.

New assets appear in the Library straight away with a clear name (e.g. "Cut of
<title>").

## 7. Known limitations

1. **MVP editing** — trim/audio/silence go through ffmpeg, with no preview of the result
   before saving (the result shows up in the Library as a new asset).
2. **Silence scanning** uses fixed detection parameters (−35 dB / 0.5 s); only `pad` is
   adjustable.
3. **Fullscreen** depends on the webview engine's support (Tauri).
4. **Replace audio** shorter than the clip is padded with silence at the end (no
   stretching/looping).
5. Every edit writes a **new file** (temporary double disk usage until the original is
   deleted).

## 8. Troubleshooting

| Symptom | Cause and what to do |
|---|---|
| **"Video source unavailable"** | The file was moved/deleted or the path is unreachable. Check the asset is present (Library → "Show the original"). |
| **"Couldn't play this video"** | The codec isn't supported by the webview engine. Convert the asset to MP4/H.264 in the Library and open it again. |
| **Trim is disabled** | **Out ≤ In** — pick a range where the end is after the start. |
| **"Remove silences" is disabled** | No keep ranges (no silence found or not scanned yet) — press **Re-scan silences**. |
| **"Couldn't save audio" / "Couldn't trim"** | ffmpeg is missing (build without tools) or the file is busy. Check dependencies (Settings → tools) and retry. |

## See also

- [RECORDER-GUIDE.en.md](RECORDER-GUIDE.en.md) — screen recording and recording projects.
- [ROADMAP-EDITOR.md](ROADMAP-EDITOR.md) — editor/export engine (E0–E5).
- [RECORDER-LIMITATIONS.md](RECORDER-LIMITATIONS.md) — recorder limitations.
