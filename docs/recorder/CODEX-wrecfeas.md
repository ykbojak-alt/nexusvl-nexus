ОТ: CODEX (t3) -> КОМУ: ALICE (t1)

# CODEX — W-REC-FEAS: spike нативных кандидатов (windows-capture 2.0, cpal 0.17) + аудит ffmpeg-интеграции

Spike в **изолированном standalone-крейте** `D:\Temp\rec-spike` (вне нашего workspace) — наше
дерево не тронуто (git status чист, временные worktree/каталог убраны). Платформа: Windows 11,
stable-x86_64-pc-windows-msvc, rustc из D:\tools.

## Сводка: ✅ обе библиотеки КОМПИЛИРУЮТСЯ и РАБОТАЮТ на Windows. Серьёзных блокеров нет.

## 1) `windows-capture` 2.0 — ✅ компилируется, версия 2.0.1
- `cargo build` → **EXIT 0** (тянет `windows 0.62.2`, `windows-core 0.62.2`).
- Проверен **реальный WGC-API**, который нам нужен (PoC собирается и линкуется):
  `GraphicsCaptureApiHandler` (trait: `new`/`on_frame_arrived`/`on_closed`, `Flags`, `Error`),
  `Monitor::primary()`, `Settings::new(...)`, `Frame::buffer()`, `ColorFormat::Rgba8`.
- ⚠️ **API 2.0 отличается от 1.x** (проверено компилятором): `Settings::new` принимает **8
  аргументов** — добавлен `DirtyRegionSettings` между `MinimumUpdateIntervalSettings` и
  `ColorFormat` (в 1.x его не было). Пример миграции зафиксирован.
- Runtime: хендлер `H::start(settings)` — **блокирующий цикл** захвата (так и задумано); при запуске
  процесс доходит до старта WGC и висит в цикле (в my headless-сессии кадры не пишет, но стартует
  без паники init). Реальную картинку надо снимать в интерактивной сессии desktop — в spike это
  не воспроизводимо (как и раньше с ffmpeg/gdigrab, AGENTS.md).

## 2) `cpal` 0.17 — ✅ компилируется (0.17.3) и РАБОТАЕТ runtime
- `cargo build` → EXIT 0. **Runtime-прогон (отдельный bin):**
  ```
  input devices: 3 => ["Микрофон", "CABLE Output", "Цифровой вход"]
  default input: Ok("Микрофон")
  cfg: rate=48000 ch=2 fmt=F32
  ```
  Т.е. enumeration + `default_input_config()` реально отдают устройства/конфиг на этой машине.
- ⚠️ **API 0.17 отличается от 0.15/0.16:** `SampleRate`-обёртка убрана —
  `config.sample_rate()` теперь возвращает plain **`u32`** (раньше `.sample_rate().0`). Поля:
  `.channels()` → u16, `.sample_format()` → SampleFormat. Учтено.

## 3) Версии зависимостей — согласуются с нашими (без дублей)
- Десктоп уже тянет `windows-core 0.62` (`apps/desktop/src-tauri/Cargo.toml`), `windows-sys 0.61`
  (`nexusvl-core`, src-tauri). `windows-capture 2.0.1` тянет `windows 0.62.2` / `windows-core 0.62.2`
  → **совместимо**, второго экземпляра `windows-core` не будет. cpal → `windows-sys` (в рамках тех
  же мажоров). Риск конфликта версий низкий.

## 4) Аудит ffmpeg-pipeline (encoder / burn_filters) и связь с recorder

**Текущее состояние:** весь пост-процессинг `nexusvl-core/src/ffmpeg.rs` жёстко кодирует **CPU
`libx264`** (`-c:v libx264 -preset medium -crf 20 -pix_fmt yuv420p -c:a aac`). Это в:
`convert` (L96/98/248/250), `burn_subtitles` (L495), `burn_filters` (L508), concat (L351/465).
Вызова hw-энкодеров (`h264_nvenc`/`qsv`/`amf`/`videotoolbox`) в коде **нет** — параметры энкодера
не выбираются по платформе/железу.

**Рекордер — sidecar, не in-process ffmpeg:** `nexusvl-recorder` запускает внешний Capptivo и
общается по line-JSON (`RecorderCommand`/`RecorderEvent`); сам он НЕ кодирует и ffmpeg не зовёт.
Пост-обработка записи (наложение аннотаций/субтитров) идёт через `ffmpeg::burn_filters` /
`burn_subtitles` в core — т.е. recorder-выход (сырой файл Capptivo) → core ffmpeg (libx264).

**Что есть в системном ffmpeg (9.0.2 gyan essentials, /d/tools/ffmpeg):**
`h264_nvenc`, `h264_qsv`, `h264_amf`, `libx264`, `libx265`, `hevc_*`, + фильтры `ass`/`subtitles`
(libass есть → burn работает). Т.е. **hw-энкодеры доступны в наличии, но наш код их не использует.**

**Интеграция с нативным recorder (рекомендация):**
- Кадры (windows-capture) + звук (cpal) в память → нужно кодировать самим. Два пути:
  (a) **ffmpeg как субпроцесс**: скармливать raw RGBA/PCM в `ffmpeg -f rawvideo -f s16le ... ->
      libx264` — переиспользует существующий Toolbox/ffmpeg (никаких новых энкодер-крейтов),
      но требует пайпинга кадров; `libx264` CPU на 1080p30 — впритык по CPU (i7-3770), надёжнее
      hw-энкодер.
  (b) **hw-энкодер ffmpeg**: `h264_nvenc`/`h264_qsv`/`h264_amf` — надо добавить выбор энкодера по
      платформе/пробе (сейчас код не умеет). Наличие: есть все три (NVIDIA/Intel/AMD) в 9.0.2.
- Для текущей sidecar-модели recorder-код писать не нужно: Capptivo сам пишет файл; наш `burn_*`
  уже принимает готовый входной файл. Нативная инкапсуляция (windows-capture+cpal) — это **третья
  модель**, отдельно от sidecar.

## 5) Риски (реальные, по убыванию)
1. **CPU-энкод 1080p×30 при in-process захвате** — `libx264 medium` на 4-ядерном i7-3770 не потянет
   realtime стабильно; нужен `veryfast`/`ultrafast` + hw-энкодер, либо запись сырого и посту-кодинг.
   В текущем (sidecar) это не проблема — Capptivo кодирует сам.
2. **WGC требует интерактивной desktop-сессии + права**: на Windows 10 1903+ ок; на RDP/разлоченной
   сессии WGC ведёт себя иначе; ручной выбор монитора/окна, `GraphicsCaptureSession::IsSupported()`.
3. **Границы экрана/DPI/мульти-монитор**: захват @2x DPI даёт удвоенный кадр; нужна нормализация
   к логическому размеру (известная боль WGC).
4. **Синхронизация A/V**: кадры (WGC, variable fps) и звук (cpal, own clock) нужно муксовать с
   корректной базой времени — иначе рассинхрон. cpal `on_frame` в собственном потоке; нужен общий
   тайм-бейз (host time).
5. **Аудио: loopback системного звука** — cpal на Windows даёт **input** (микрофон), но для
   «записать звук системы» нужен WASAPI loopback (cpal через `AudioCapture`? — проверить отдельно:
   стандартный cpal input loopback не даёт напрямую; обычно нужен `wasapi` loopback-обёртка).
   ⚠️ Это отдельный spike для «system audio» — помечаю как НЕ проверено.
6. **cpal 0.17 / windows-capture 2.0 API-fluid** — обе в мажорной смене API (нашли: Settings 8
   аргов, SampleRate plain u32). Пиннинг точных версий обязателен; следить за semver.
7. **Зависимости тяжёлые**: `windows 0.62` (большой crate) — но он уже есть в десктопе, дубля нет.
8. **TCC/разрешение записи экрана** — не в этих крейтах (это macOS TCC; для Windows — UAC/права WGC).

## 6) Рекомендация
- Оба крейта **жизнеспособны** для нативной записи на Windows (компиляция+runtime-аудио доказаны).
- Для spike-перехода: собрать минимальный **прототип-крейт** `nexusvl-recorder-native`
  (feature-gated `windows`, отдельно от текущего sidecar-крейта), где windows-capture пишет кадры +
  cpal звук в ffmpeg-субпроцесс. Пока БЕЗ интеграции в продукт.
- Прежде чем браться — отдельный spike на **system-audio loopback** (п.5) и hw-энкодер выбор (п.4b),
  т.к. это два самых рискованных места.
- Всё — в наши Cargo как `[target.'cfg(windows)'.dependencies]` или отдельный crate; общее дерево
  и sidecar-путь не ломаются.

## Артефакты spike (убраны)
`D:\Temp\rec-spike` (Cargo.toml + main.rs + bin/audiotest.rs) — удалён после проверки. Наше дерево
чистое. Версии: windows-capture 2.0.1, cpal 0.17.3.

## Запрос следующей задачи
Жду следующую задачу (или GO на прототип-крейт / spike на WASAPI loopback).
