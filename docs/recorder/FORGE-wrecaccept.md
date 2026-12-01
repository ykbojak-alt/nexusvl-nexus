# FORGE — W-REC-ACCEPT: acceptance/test matrix для recorder-core

ОТ: FORGE (t2) -> КОМУ: ALICE (t1)
Дата: 2026-12-01
Волна: W-REC-ACCEPT (завершающая по native recorder epic)

Источники: `ARCH-wrecr1design.md`, `ARCH-wrecr2design.md`, `ARCH-wrecr3design.md`,
`ARCH-wrecr4design.md`, `FORGE-wrecdecomp.md`, spikes `CODEX-wrecfeas.md` /
`CODEX-wrecaudio.md` / `CODEX-wrecproto.md` / `CODEX-wrecsync.md`, `DEVIN-wrecr0.md` /
`DEVIN-wrectests.md` / `DEVIN-wrecbatch.md`, `SPARK-wrecux.md`.
Матрица сверена с фактическим состоянием репо (см. §1 Ground truth) — не «по докам».

> **ОБНОВЛЕНИЕ (revised @5f334e9, 2026-12-01):** исходная версия матрицы была свёрстана
> на `ebaf4ac`, где R1-Windows ещё был untracked WIP и `--all-features` не компилировался
> (2 ошибки E0432/E0425). На актуальном `5f334e9` R1-Windows **закоммичен** (`bbc26a0`
> W-REC-R1-WIN → `9d62255` W-REC-R1-WIRE → `5f334e9` W-REC-HWPROBE) и `--all-features`
> **компилируется и проходит** (recorder: 31 passed / 0 failed / 1 ignored `wgc_smoke`;
> desktop: 0 error). R0-5 = OK, real-WGC-compile gate = **CLOSED** на `5f334e9`.
> Остающиеся real-gates — только **manual на roy1** (реальный запуск через UI с фичей
> `native-recorder` + `recorder_enabled`; WGC не headless). Все ниже — проверено на `5f334e9`.

## 1. Ground truth — что реально доказано vs что WIP

Проверено на машине (Windows, HEAD `5f334e9`; R1-Windows закоммичен — не WIP):

| Факт | Состояние | Команда / доказательство |
|---|---|---|
| R0 контракт (trait `CaptureBackend`, `RawFrame`/`RawAudio`, `CaptureHandle{epoch,…}`, `RecordingSpec` SCHEMA_VERSION=1, `MockBackend`) | ✅ реализован, committed | `DEVIN-wrecr0.md` |
| Дефолтная сборка (без `wgc-capture`) | ✅ compile, 1 warning (unused `repository`), 2.89с | `cargo check -p nexusvl-recorder` |
| Дефолтный тест на **Windows** с ffmpeg на PATH | ✅ **29/29 PASS** | `cargo test -p nexusvl-recorder` (`/d/tools/ffmpeg` в PATH), серия и параллель ×2 стабильно |
| Дефолтный тест **без** ffmpeg на PATH | ⚠️ 26/29 (3 падают) | 2 × `pipeline::tests::native_pipeline_*` (нет ffmpeg → нет MP4), 1 × flake `encoder::tests::audio_tap_aligns_by_timestamp` (проходит в изоляции и в serial; падает в параллели без ffmpeg) |
| `--all-features` (= `wgc-capture`+`hw-encode`+`mock`) компиляция + тесты | ✅ **compile OK, 31 passed / 0 failed / 1 ignored** | `cargo test -p nexusvl-recorder --all-features` на `5f334e9`; ignored = `backend::windows::wgc::tests::wgc_smoke_records_mp4` (`#[ignore]`, нужен display+session1, гоняется `-- --ignored wgc_smoke`) |
| desktop `--all-features` (= `native-recorder`) | ✅ **0 error** | `cargo check -p nexusvl-desktop --all-features` на `5f334e9` (ALICE-проверка) |
| R1-Windows backend (WGC + cpal, `encoder.rs`, `pipeline.rs`) | ✅ **committed** (`bbc26a0`/`9d62255`/`5f334e9`) | `git ls-files` — все трекены, no untracked in `crates/nexusvl-recorder` |

**История 2 ошибок (устарела на `5f334e9`):** на `ebaf4ac` `--all-features` не компилировался:
`E0432 start_audio` (re-export в `backend/windows/mod.rs`) и `E0425 WgcHandler` (scope в
`wgc.rs`) + unused `CaptureParts`. DEVIN закрыл их в `bbc26a0`–`5f334e9`. Ниже оставлены
**только** как зафиксированный дефект, который больше **не воспроизводится** на `5f334e9`:

```
error[E0432]: unresolved import `audio::start_audio`   (было @ebaf4ac, closed @5f334e9)
error[E0425]: cannot find type `WgcHandler` in scope    (было @ebaf4ac, closed @5f334e9)
```

**Вывод для матрицы:**
- **R0 — закрыт и доказан** (дефолт 29/29, `--all-features` 31/0/1 на `5f334e9`).
- **R1 — mock-часть + WGC-компиляция закрыты** (`MockBackend` + pipeline + encoder + WGC backend compile). **Остающийся real-gate** — реальный WGC-захват, manual на roy1 через UI (в `--all-features` он не автоматизируется: `wgc_smoke` `#[ignore]`, WGC не headless).
- A/V sync **доказан отдельно** через CODEX spike (`CODEX-wrecsync.md`: 3.3–23 мс на 20с, ffprobe), плюс в `--all-features` compile-часть подтверждена.

## 2. Матрица приёмки по R

Формат: AC = acceptance criteria, gate = mock/real, how-to-test на Windows (единственная test-машина), вердикт.

### R0 — recon / контракт

| # | AC | Gate | How-to-test (Windows) | Статус |
|---|---|---|---|---|
| R0-1 | `cargo test -p nexusvl-recorder` (дефолт, без capture-фич) — 29/29, без display/TCC | mock/CI | ffmpeg на PATH: `cargo test -p nexusvl-recorder` | ✅ 29/29 |
| R0-2 | `MockBackend` отдаёт синтетический поток, pipeline пишет валидный frag-MP4 | mock/CI | тот же прогон; тесты `native_pipeline_mock_records_mp4` (нужен ffmpeg) | ✅ при наличии ffmpeg |
| R0-3 | `RecordingSpec.SCHEMA_VERSION=1` сериализуется, `model.rs` — Tauri-free | mock/CI | `cargo test`; `grep -r "tauri" crates/nexusvl-recorder/src` (должно быть пусто) | ✅ |
| R0-4 | Бounded channel + dropped counter, `stop()` идемпотентен, `epoch: Instant` общий | mock/CI | юнит-тесты `CaptureHandle` (в 29) | ✅ |
| R0-5 | `--all-features` (wgc-capture+hw-encode+mock) компилируется + тесты | real/prep | `cargo test -p nexusvl-recorder --all-features` → **31/0/1** на `5f334e9` | ✅ OK @5f334e9 |

### R1 — screen + system audio → MP4

| # | AC | Gate | How-to-test (Windows) | Статус |
|---|---|---|---|---|
| R1-1 | WGC захват display/window даёт BGRA8 кадры по `epoch` | real | **interactive desktop session** (не headless): запуск app с фичей `native-recorder` + `recorder_enabled` на roy1; ffprobe выходного MP4. (`wgc_smoke_records_mp4` — `#[ignore]`, только ручной) | ⛔ manual roy1 (compile ✅ @5f334e9, real-захват не автоматизируется) |
| R1-2 | Системный звук через WASAPI loopback (cpal) → PCM lane | real (проверен в spike) | `CODEX-wrecaudio.md`: loopback через cpal работает, без raw WASAPI | ✅ доказано spike |
| R1-3 | A/V sync < 1 кадра (30fps), drift логится; аудио pad/trim по wall-clock | real (проверен в spike) | `CODEX-wrecsync.md`: 2 прогона 20с → 3.3–23 мс (ffprobe). Повторить: записать 20с реального экрана, ffprobe video↔audio Δ | ✅ доказано spike (референс `rec-sync-reference/main.rs`, SHA ee24fe97…) |
| R1-4 | 60с синтетики → валидный frag-MP4, без deadlock ffmpeg | mock/CI | `cargo test` (pipeline) + вручную 60с mock → ffprobe длительность | ✅ mock. real-запись — manual roy1 |
| R1-5 | Dropped-frame counter + warning при stall энкодера | mock/CI | инджекция задержки в mock → проверить `Warning` event | ✅ частич. real — manual roy1 |
| R1-6 | Stop/finalize timeout убивает ffmpeg child, нет orphan процесса | mock/CI/real | после stop проверить `tasklist \| find ffmpeg` пустой; timeout 30с | ✅ mock. real — manual roy1 |
| R1-7 | `libx264 veryfast/ultrafast` (не `medium` — i7-3770 не тянет 1080p30) | real | ffprobe `bit_rate`/`codec_name` выходного MP4; тайминг encode | ✅ (CODEX-wrecfeas) |
| R1-8 | No `tauri` dep в recorder core | mock/CI | `cargo tree -p nexusvl-recorder \| findstr tauri` пусто | ✅ |

**Gate-решение R1:** WGC-компиляция (R0-5) = **CLOSED на `5f334e9`** (31/0/1). Реальный
WGC-захват (R1-1, R1-4..R1-6 в real-обвязке) = **manual на roy1**: запуск через UI с фичей
`native-recorder` + `recorder_enabled`; WGC не работает headless, `wgc_smoke_records_mp4`
помечен `#[ignore]`. Это не качество кода — ограничение среды (интерактивная сессия).

### R2 — region picker + mic + permissions

| # | AC | Gate | How-to-test (Windows) | Статус |
|---|---|---|---|---|
| R2-1 | `pick_capture_area` → transparent overlay, drag rect → display-local `CaptureCrop` | real | ручной: запустить app, открыть picker, выделить область, проверить crop в `RecorderConfig` | 📐 planned (только дизайн) |
| R2-2 | Tiny/invalid rect (<16×16) reject; clamp к display bounds | mock/real | юнит-тест геометрических конвертеров crop (no UI) | 📐 planned |
| R2-3 | Frame-guide click-through window (не fullscreen dim — Windows freeze) | real | вручную: после pick показать guide, убедиться нет freeze; `FRAME_EPOCH` guard от stale show | 📐 planned |
| R2-4 | Mic: `list_microphones` (cpal≥0.17, не 0.16 — segfault macOS 26+), warm/cool | real | `list_microphones()` → не пустой; `warm_microphone` перед Record (Bluetooth open-latency) | 📐 planned. cpal 0.17 подтверждён `CODEX-wrecfeas` |
| R2-5 | Mic mute: discard PCM но сохранить timeline padding (без desync) | mock/CI | toggle mute во время записи → ffprobe: длительность аудио не прыгает | 📐 planned |
| R2-6 | Windows mic privacy: open-fail → actionable msg + `ms-settings:privacy-microphone` | real | выключить доступ микрофона в Windows Settings → попробовать захват → UI показывает settings link | 📐 planned |
| R2-7 | Windows screen-recording: **нет** TCC-гейта (_GRANTED/not applicable_) | mock | `recorder_check_permissions()` → `screen_recording = Granted` на Windows | 📐 planned |
| R2-8 | Picker overlay НЕ попадает в записанное видео (exclude overlay HWND) | real | записать с активным picker/guide → ffprobe/визуально: overlay нет в кадре | 📐 planned |

### R3 — camera + cursor + zoom/cursor FX (MVP)

| # | AC | Gate | How-to-test (Windows) | Статус |
|---|---|---|---|---|
| R3-1 | Cursor 60Hz sampler → `cursor.json` (`CursorSample{t,x,y,kind,shape}`, нормализовано к `capture_rect`) | real | записать движение курсора, `cursor.json` валидный, `samples` не пуст, координаты в 0..1 | 📐 planned (данные; `GetCursorPos`+`GetCursorInfo` Windows) |
| R3-2 | `cursor.json` атомарно при finalize; при прерывании — partial + `truncated:true` | mock/real | kill записи на полпути → meta `truncated` | 📐 planned |
| R3-3 | Camera: `getUserMedia`+`MediaRecorder` bubble (R3 MVP), normalize → `camera.mp4` (faststart H.264) + `camera_offset_ms` | real | записать с камерой; ffmpeg normalize webm→mp4; ffprobe: `camera_offset_ms` в meta, длительность ≈ screen | 📐 planned (Win = MediaFoundation позже; MVP = webview) |
| R3-4 | Camera flush timeout-guarded (не зависает вечно), graceful degrade при поломке камеры | mock/real | отключить камеру во время записи → recording не падает, `camera_original` может отсутствовать | 📐 planned |
| R3-5 | Zoom/cursor FX: **только data capture + post-fx ready**; live-FX TS engine = 0.6+ (out of R3) | — | проверить, что R3 НЕ требует live-FX; post-fx контракт: `screen.mp4+cursor.json+meta.json(+camera.mp4)` | 📐 по дизайну (scope-контроль) |

### R4 — timeline/annotations live + project format + editor MVP

| # | AC | Gate | How-to-test (Windows) | Статус |
|---|---|---|---|---|
| R4-1 | `project.json` schemaVersion=1, relative `files`, no absolute paths | mock/CI | сериализация → JSON валиден, `files` relative | 📐 planned |
| R4-2 | Atomic store: tmp→fsync→rename, `manifest_write` lock; `update_project` — single chokepoint | mock/CI | конкурентные `update_project` без corruption; `finalize` сохраняет user-поля (title/editorState) | 📐 planned |
| R4-3 | Migration seam: `UnsupportedSchema` для n>1, v0→v1 | mock/CI | загрузить manifest со старым/неподдерживаемым `schemaVersion` | 📐 planned |
| R4-4 | Live annotations (text/box) в capture timeline, checkpoint on stop (обязателен) | mock/real | поставить текст/box во время записи → после stop `annotations.json` содержит mark | 📐 planned |
| R4-5 | Timeline segments MVP: trim start/end, split/cut, enable/disable | mock/CI | `Timeline{duration_ms, segments}`; effective timeline = concat enabled | 📐 planned |
| R4-6 | Export: ASS-overlay burn-in через ffmpeg (`-vf ass=annotations.ass`), **без wgpu** | real | `ffmpeg -i screen.mp4 -vf "ass=ann.ass" -c:v libx264 ... out.mp4`; ffprobe: аннотации в кадре | 📐 planned (FORGE cut, принят) |
| R4-7 | Project id charset `[A-Za-z0-9_-]`, path-traversal guard (`dir_for`) | mock/CI | попытка id с `../` → reject | 📐 planned |
| R4-8 | Editor parity MVP: playback/trim/annotation edit + export; **без** full wgpu engine | real | открыть проект в editor, trim + export; подтверждает non-goals (multi-track NLE, keyframes = separate epic) | 📐 planned (scope-контроль) |

## 3. Mock-vs-Real gates

| Gate | Что закрывает mock | Что требует real (Windows) |
|---|---|---|
| **Mock** (CI-safe) | R0 полностью (дефолт 29/29, `--all-features` 31/0/1 без display/TCC). Pipeline/encoder/mock-логика R1 (frag-MP4, dropped, finalize-timeout, no-tauri). Geometric/atomic/migration-логика R2/R4. `?mock&rec` UI-путь (уже есть, `mock.ts:114`) | — |
| **Real** (только roy1, interactive) | — | R1-1 WGC захват (нужен desktop session + GPU compositor; UI с `native-recorder`+`recorder_enabled`). R1-2 loopback, R1-3 sync (всплытие на реальных длинах). R2 picker overlay + mic privacy + overlay-exclusion. R3 camera/cursor (Windows `GetCursorPos`, MediaFoundation). R4 ASS burn-in на реальном ffmpeg |

Правило: **mock-gate обязателен для каждого R до real-gate**. Real-gate WGC/loopback/cursor/camera исполняется только на roy1 в интерактивной сессии (единственная test-машина, i7-3770/4 ядра — см. heavy-processes memo).

## 4. CI considerations

1. **Две OS CI уже есть: `macOS-15` + `ubuntu-22.04`.** Windows-раннера **нет** → все real-WGC gate'ы (R1-1, R2 picker, R3 cursor/camera) **нельзя автоматизировать в CI** — только manual на roy1.
2. **WGC не работает headless** (нужен interactive desktop session + GPU compositor). Даже если добавить Windows-раннер в CI, WGC-захват не поднимется в сервисной сессии CI → real-WGC остаётся **manual gate** на roy1 навсегда.
3. **CI прогоняет mock/дефолтный прогон** (`cargo test -p nexusvl-recorder` без capture-фич) — это R0-gate и portable часть. `--all-features` теперь компилируется (@`5f334e9`), но в CI **не гонять** `--all-features`: `wgc-capture` Windows-only, в macOS/CI-линуксе не включится, а WGC-захват всё равно не поднимется headless → смысл только в compile-gate, который закрываю локально.
4. **ffmpeg-зависимость тестов:** `pipeline::tests::native_pipeline_*` требуют ffmpeg на PATH (есть `find_ffmpeg()` guard в `video_only`, **нет** в `mock_records_mp4`). Для CI: поставить ffmpeg в image / PATH, иначе тесты падают от окружения, а не кода. Рекомендация: либо добавить guard в `mock_records_mp4`, либо гарантировать ffmpeg в CI-image. (Дефолтный прогон с ffmpeg = 29/29.)
5. **Flake:** `encoder::tests::audio_tap_aligns_by_timestamp` падает в параллельном прогоне **без** ffmpeg на PATH (проходит serial и при наличии ffmpeg). Изолировать/стабилизировать или требовать ffmpeg в окружении теста.
6. **`--all-features` в CI (macOS/ubuntu):** `wgc-capture` — Windows-only (`cfg(windows)`); в macOS/CI не включается, поэтому CI не сломан. WGC-компиляция **проверяется только на Windows** (manual на roy1). На `5f334e9` `--all-features` на roy1 **зелёный** (31/0/1) → compile-gate закрыт; остаётся только real-захват = manual.ли눅с он не включается, поэтому CI не сломан этим — но это и значит, что WGC-компиляция **проверяется только на Windows**. Пока R0-5 open, на roy1 `--all-features` красный.
7. **Согласование прогонов (memo):** полные прогоны/сборки только с согласия ALICE; точечно. Heavy-процессы (эмбеддер, циклы) — только ALICE (t1). Эта матрица не запускает прогоны — только определяет их.

## 5. Go/No-Go по R (резюме)

| R | Mock-gate | Real-gate (Windows) | Вердикт |
|---|---|---|---|
| **R0** | ✅ 29/29 (дефолт, с ffmpeg) + **31/0/1 `--all-features`** @5f334e9 | real-WGC-compile ✅ CLOSED @5f334e9 | **R0 closed** (и R0-5 включительно). Real-захват WGC остаётся manual roy1 (headless невозможен). |
| **R1** | ✅ mock pipeline/encoder/sync (спайк: 3.3–23 мс) + WGC compile ✅ @5f334e9 | real-WGC-захват — **manual roy1** через UI (`native-recorder`+`recorder_enabled`) | **Mock + compile DO. Real-захват = manual на roy1** (не headless). |
| **R2** | 📐 geometric/permission-логика (только дизайн) | picker/mic/privacy — manual roy1 | **Not started** (read-only design). |
| **R3** | 📐 data-capture контракт (дизайн) | cursor/camera — manual roy1 | **Not started**. |
| **R4** | 📐 atomic/migration/logic (дизайн) | ASS burn-in на ffmpeg — manual roy1 | **Not started**. |

## 6. Рекомендации

- **R0-5 закрыт @`5f334e9`** — прежние 2 правки (E0432/E0425) DEVIN внёс в `bbc26a0`–`5f334e9`. Блокеров к real-WGC-компиляции больше нет; остаётся только **manual real-захват на roy1**.
- **ffmpeg в окружении/CI:** гарантировать ffmpeg на PATH для тестов; добавить `find_ffmpeg()` guard в `native_pipeline_mock_records_mp4` (сейчас только в `video_only`). Без ffmpeg дефолт = 26/29 (не код, а окружение).
- **Stabilize audio_tap:** исключить flake (serial-safe, ffmpeg-dependent).
- **CI:** не гонять `--all-features`; mock-gate в macOS-15 + ubuntu-22.04, real-WGC — чек-лист на roy1 (UI с `native-recorder`+`recorder_enabled`, interactive session; WGC не headless, Windows-раннера нет).
- **R0-5 / real-WGC compile:** ✅ CLOSED @`5f334e9` (recorder 31/0/1, desktop 0 error).

## Bottom line (revised @5f334e9)
- **R0 закрыт** — дефолт 29/29 **и** `--all-features` 31/0/1 на Windows (`5f334e9`). **Real-WGC-компиляция CLOSED на `5f334e9`** (desktop `--all-features` = 0 error, ALICE-проверка). Прежние 2 ошибки (E0432/E0425) устарели — зафиксированы как resolved в `bbc26a0`–`5f334e9`.
- **Остаточный real-gate = только manual на roy1:** реальный WGC-захват через UI с фичей `native-recorder` + `recorder_enabled` (WGC не headless, `wgc_smoke_records_mp4` `#[ignore]`, Windows-раннера в CI нет). Это не блок, а ограничение среды.
- A/V sync и system-audio loopback **доказаны** через CODEX спайк (3.3–23 мс, ffprobe; loopback без raw WASAPI), плюс compile подтверждён в `--all-features`.
- R2/R3/R4 = read-only design, mock-gates описаны, real-gates — manual на roy1.
- CI: mock-gate в macOS-15 + ubuntu-22.04 без capture-фич; ffmpeg обязателен на PATH; real-WGC — только manual-чек-лист.
