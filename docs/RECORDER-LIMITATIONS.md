# Recorder — known limitations (user-facing)

Описание ограничений нативного экранного рекордера NexusVL для пользователя.
Файл в `docs/RECORDER-LIMITATIONS.md`, ссылают `README.md` / `README.en.md`
и `ROADMAP-RECORDER.md`.

## Что работает

Нативный рекордер (Windows; фича `native-recorder` — **в сборке по умолчанию**,
`recorder_enabled` = **`true` на Windows** по умолчанию, конфигурируется в
Settings → Screen recording):

- **Захват экрана** (WGC, Windows.Graphics.Capture): полный экран, окно или
  пользовательская область (region picker).
- **Системный звук** (WASAPI loopback через cpal) + **микрофон** (cpal ≥0.17).
- **A/V sync:** общий `epoch` (Instant), per-chunk timestamps, pad/trim аудио к
  видео-wallclock, `setpts`-retime WGC variable-fps. Показано: 3.3–23 мс drift
  (20 с реальных записей, ffprobe).
- **Энкодер:** FFmpeg `libx264 veryfast` (дефолт, фрагментированный MP4,
  crash-resilient). HW-encode (nvenc/qsv/amf) — probe есть (`W-REC-HWPROBE`),
  дефолт = `libx264 veryfast` (i7-3770 не тянет `medium` при 1080p30).
- **Курсор** (R3): 60 Hz sampler → `cursor.json` (нормализованные координаты,
  `GetCursorPos`/`GetCursorInfo` на Windows). Clicks (event tap / Input
  Monitoring) — R3.1, не в MVP.
- **Камера** (R3 MVP): webview `getUserMedia`+`MediaRecorder` в отдельном
  bubble. Native MediaFoundation/AVFoundation — R3.1/R4 (не в MVP).
- **Аннотации** (R4 MVP): text/box во время записи и в редакторе,
  checkpoint на stop. ASS-overlay burn-in через ffmpeg (`-vf ass=…`),
  **без wgpu engine** (FORGE cut). Полный wgpu compositor/editor = 0.6+.

## Ограничения

### Платформа

| Ограничение | Детали |
|---|---|
| **Windows-only** (flip выполнен `0bc0ec2`) | `recorder_enabled: true` по умолчанию (`cfg!(windows)`) — только Windows. macOS SCK/scap (`scap = "=0.0.8"` pin, `screencapturekit-sys`) и Linux xdg-desktop-portal + PipeWire — **не реализованы** (post-flip). На macOS/Linux `recorder_enabled` остаётся `false` (fallback sidecar Capptivo). |
| **WGC не работает headless** | Нужен interactive desktop session + GPU compositor. Real-test = только manual на roy1, не CI. Windows-раннера в CI нет. |
| **HW-encode не по дефолту** | nvenc/qsv/amf — opt-in. Дефолт = `libx264 veryfast` (CPU). На i7-3770 `libx264 medium` при 1080p30 — слишком медленно. |

### Функциональные

| Ограничение | Детали |
|---|---|
| **R3 live-FX TS engine = 0.6+** | Live zoom/follow/cursor smoothing в webview canvas — вне R3 MVP. R3 = data capture (raw + cursor + post-FX ready) + ASS-overlay burn-in в редакторе. |
| **R4 editor parity = MVP, не full** | Timeline trim/cut/enable + annotation edit + ASS-overlay export. Multi-track NLE, keyframes, masks, transitions, full wgpu compositor — **separate epic** (0.6+). |
| **Clicks (R3.1)** | Cursor movement + shape — в R3. Click events (event tap / Input Monitoring / low-level hook) — R3.1, permission-gated, не в MVP. |
| **Camera native = R3.1/R4** | R3 MVP = webview `getUserMedia`+`MediaRecorder`. Native MediaFoundation (Windows) / AVFoundation (macOS) — R3.1/R4. |
| **Multi-monitor DPI** | WGC — per-monitor-DPI-aware. Multi-monitor + scale-factor >1 — edge cases (DPI-конвертация в region picker). |
| **Long recordings (>несколько минут)** | Аудио-чанки накапливаются в памяти (`Vec<Chunk>` с timestamps). Для очень длинных записей — либо стрим-мукс на лету (ffmpeg `-itsoffset`), либо периодическая запись. R1 — in-memory. |
| **Camera ingest — произвольный путь (MED-Y, accepted)** | `recorder_camera_ingest` принимает файл с любого пути, выбранного пользователем через file picker (webview trusted). Файл нормализуется и копируется в project dir — исходник не трогается. Остаточный риск: скомпрометированный/вредоносный webview-контент теоретически мог бы указать путь вне recordings root — принято как есть (webview — trusted surface), containment проверяется только для project dir, не для source-файла. Задокументировано по решению ALICE/CODEX R4-VERIFY. |

### Известные риски (из спайков)

| Риск | Статус |
|---|---|
| A/V sync | ✅ доказан (CODEX `rec-sync-reference/main.rs`, 3.3–23 мс, ffprobe) |
| WASAPI loopback | ✅ доказан (CODEX `CODEX-wrecaudio.md`, cpal, без raw WASAPI) |
| WGC compile | ✅ @`5f334e9` (recorder `--all-features` 31/0/1, desktop 0 error) |
| WGC real-захват | ⏳ manual roy1 (не headless, `wgc_smoke_records_mp4` `#[ignore]`) |
| macOS SCK/scap pin | 📐 design (`ARCH-wrecmac.md`), не реализован |
| Linux portal/PipeWire | 📐 design, не реализован |

## Что не в текущем flip (post-flip)

- macOS SCK/scap backend (display + window + system audio + cpal mic)
- Linux xdg-desktop-portal + PipeWire + Pulse
- R3 native camera (MediaFoundation / AVFoundation)
- R3.1 clicks (event tap / Input Monitoring)
- R4 full editor (wgpu compositor, multi-track NLE, keyframes)
- HW-encode по дефолту (nvenc/qsv/amf)
- Live-FX TS engine (real-time zoom/pan/cursor smoothing)

## Ссылки

- `docs/ROADMAP-RECORDER.md` — epic roadmap + milestone-статус
- `docs/recorder/ARCH-wrecr1/r2/r3/r4design.md` — design docs (read-only)
- `docs/recorder/ARCH-wrecmac.md` — macOS SCK/scap pin
- `docs/recorder/FOCGE-wrecaccept.md` — acceptance/test matrix (revised @`5f334e9`)
- `docs/release/RECORDER-NATIVE-CONTRACT.md` — R0 контракт
- `docs/recorder/rec-sync-reference/main.rs` — CODEX A/V sync референс
  (SHA `ee24fe97d5dfb473c7d1788f1c916a2713abebc9db05f8d6e76a8be5ca3724db`)
