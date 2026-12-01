# FORGE (t2) -> ALICE (t1) — W-REC-DECOMP: Capptivo → native recorder milestone plan

Дата: 2026-12-01. Репозиторий: `D:\nexus\captae-nexus` (master @ `5b0d63d`).
Источник для ссылок на пути: `D:\Temp\capptivo-recon` — полный клон `SECHAK-AG/capptivo` **v1.0.4** (`git log`: `2ad85b0 v1.0.4`), MIT.
Задача: декомпозиция Capptivo на milestone-план для NexusVL — бесконечный маппинг module→target (nexusvl-recorder crate, Record.tsx, Library, Settings), mock-first (`?mock&rec` уже есть). Формат: R0 recon/contract, R1 screen+system audio→mp4, R2 region picker+mic, R3 camera+zoom+cursor FX, R4 timeline/annotations live+project format+editor parity. Каждый milestone: files, dependencies, test gate, risk. Отчёт + копия + nx send t1 + nx keys t1 enter.

## 0. Стратегическая рамка

**Цель:** постепенно заменить «user-installed sidecar + import» (модель 0.4.0) на **встроенный** рекордер NexusVL, переиспользуя архитектуру и код Capptivo (MIT — совместим с AGPL-3.0). Каждый R — самостоятельный горизонтальный слой с работающим демо на `?mock&rec` и без внешнего Capptivo.

**Принципы:**
1. **Mock-first:** каждый milestone сначала реализуется на `nexusvl-recorder` `mock` feature (MetronomeSource/`MockSidecar`), UI и команды тестируются через `?mock&rec` без реального захвата. Это уже работает (mock.ts:114 `recorderEnabled: q.has("rec")`).
2. **Tauri-free ядро:** по образцу Capptivo (`recorder/mod.rs` — «Tauri-free per §14»): вся логика захвата/кодирования/курсора — в `nexusvl-recorder` + `nexusvl-core`, Tauri-обвязка (`recorder_cmds.rs`) — тонкий слой invoke+emit.
3. **Контракт через `RecordingSpec`/`RecorderEvent`:** уже есть (`model.rs`). R1–R4 расширяют его версионно (schemaVersion), не ломая существующих `launch/import`-callers.
4. **Sidecar сохраняется как fallback:** Capptivo sidecar и `recorder_import_scan` остаются; native-бэкенд — альтернативный backend за тем же интерфейсом.

**Карта Capptivo → NexusVL (сводно):**

| Capptivo module (`src-tauri/src/…`, `src/…`) | Ведёт к (NexusVL target) | Milestone |
|---|---|---|
| `recorder/mod.rs` (state machine, Tauri-free) | `nexusvl-recorder/src/session.rs` (новый) | R1 |
| `recorder/backend/{mod.rs,router.rs}` | `nexusvl-recorder/src/backend/mod.rs`, `router.rs` | R1 |
| `recorder/backend/{wgc_backend.rs,scap_backend.rs,portal_backend.rs}` | `nexusvl-recorder/src/backend/{windows,macos,linux}` (cfg) | R1 |
| `recorder/backend/{wasapi_audio,avf_device,cpal_mic,pulse_audio,system_audio,audio_forward}.rs` | `nexusvl-recorder/src/audio/*.rs` | R1/R2 |
| `recorder/{encoder,hw_encoder,hw_decoder}.rs` | `nexusvl-recorder/src/encode/*.rs` (или ffmpeg-runner core) | R1 |
| `recorder/{area_crop.rs, types.rs}`, `area_picker.rs` | `nexusvl-recorder/src/area.rs`, `area_picker` (Tauri-окно) | R2 |
| `recorder/{mic_devices,mic_warm}.rs`, `backend/{picker_sources,preview,source_preview,win_preview,window_prepare}` | `nexusvl-recorder/src/picker.rs`, `preview.rs` | R2 |
| `src/engine/{zoomMotion,videoZoomCrop,zoomFocal,cameraTransform,roundedRect,shadowSprite,gaussianBlur,backgroundBlur*,blurRegions*,canvasBlur,smartFollowCursor,editorCanvas,constants,utils,types}.ts` | `nexusvl-recorder/src/fx/*` (Rust) ИЛИ общий TS-engine | R3 |
| `cursor/mod.rs` (60Hz sampler → `cursor.json`) | `nexusvl-recorder/src/cursor.rs` | R3 |
| `project/camera_track.rs` | `nexusvl-recorder/src/camera_track.rs` | R3 |
| `project/{model,store,proxy,thumbnail,mod}.rs` (`project.json` schemaVersion=1) | `nexusvl-core/src/recorder_project.rs` (+ таблица) | R4 |
| `src/annotation/{engine,geometry,types}.ts` (pen/highlighter/eraser/shape/text) | `apps/desktop/src/pages/record/annotations/*` + `nexusvl-recorder/annotations.rs` | R4 |
| `export_h264.rs`, `export_rawvideo.rs`, `commands/{export,native_export}.rs` | `nexusvl-core/src/ffmpeg.rs` (burn/export) | R1/R4 |
| `commands/recording.rs`, `src/ipc/{bindings,events,types}.ts` | `apps/desktop/src-tauri/src/recorder_cmds.rs` (расширение) | все |
| `src/captions/*`, `cap/pipeline` (R4 опц.) | `nexusvl-core/src/subtitle.rs` (M3 уже есть) | R4+ |

---

## R0 — Recon / Contract (foundation, без нового захвата)

**Цель:** зафиксировать контракт и интерфейсы так, чтобы R1–R4 встраивались без переделки callers. Никакого реального захвата — только типы, стабы, mock, тесты, документ.

### Target files
- `crates/nexusvl-recorder/src/model.rs` — расширить `RecordingSpec` полями R2–R4 (versioned): добавить `capture: CaptureSource`(display/window/device id), `crop: Option<Rect>`, `system_audio: bool`, `mic: Option<MicSource>`, `camera: Option<CameraCfg>`, `cursor_fx: bool`, `zoom_fx: bool`. Добавить `schemaVersion`. (Borrow: capptivo `recorder/types.rs` `CaptureSource`/`RecorderConfig`, `project/model.rs` `SCHEMA_VERSION=1`.)
- `crates/nexusvl-recorder/src/backend/mod.rs` — трейт `CaptureBackend` (list_sources / start(cfg)→CaptureHandle / stop), по образцу `capptivo/src-tauri/src/recorder/backend/mod.rs`. Заглушки per-OS.
- `crates/nexusvl-recorder/src/session.rs` — `RecorderController`-подобный state machine (Idle→Prepare→Recording→Finalize), Tauri-free.
- `crates/nexusvl-recorder/src/mock.rs` — расширить `MockSidecar` до `MockBackend` (синтетические кадры/тики), чтобы `?mock&rec` управлял R1–R4 UI.
- `apps/desktop/src-tauri/src/recorder_cmds.rs` — добавить стаб-команды `recorder_sources` (list displays/windows/devices), `recorder_config` (validate spec) — возвращают mock под `?mock&rec`, иначе `unavailable`.
- `apps/desktop/src/lib/types.ts` — зеркальные TS-типы (`CaptureSource`, `CaptureConfig`, `ProjectSummary`).
- `docs/release/RECORDER-NATIVE-CONTRACT.md` (новый) — контракт IPC, версионирование, миграция sidecar→native.

### Dependencies
- Нет внешних. Основа — существующие `model.rs`/`mock.rs`/`recorder_cmds.rs`.
- Порты Capptivo-типов: `recorder/types.rs` (`CaptureSource`/`CaptureKind`/`CaptureDevice`), `project/model.rs` (`schemaVersion`).

### Test gate
- `cargo test -p nexusvl-recorder` (unit: serde round-trip `RecordingSpec`↔JSON, state machine transitions, MockBackend start/stop emit).
- `cargo test -p nexusvl-core` (regression: sidecar path не сломан).
- `npx tsc --noEmit -p apps/desktop` (TS-типы согласованы).
- `?mock&rec` — Record.tsx рендерит «sources» из mock, gated by `recorderEnabled`.
- **Красный тест обязателен:** сломать `CaptureSource` serde → round-trip падает (по правилу «тест доказывается красным»).

### Risk
- 🟡 **Over-versioning:** если контракт слишком широкий — R1–R4 упрутся в неиспользуемые поля. Mitigation: поля optional + `#[serde(default)]`, вводить по-мере R.
- 🟢 Низкий в остальном: чисто типы/стабы.

---

## R1 — Screen + system audio capture → MP4

**Цель:** реальный захват экрана (display/window) + системный звук в MP4, end-to-end **без Capptivo**. Самая тяжёлая часть (platform backends + encoder).

### Target files
- `crates/nexusvl-recorder/src/backend/windows.rs` ← порт `capptivo/src-tauri/src/recorder/backend/{wgc_backend.rs,window_prepare.rs}` (Windows Graphics Capture).
- `crates/nexusvl-recorder/src/backend/macos.rs` ← порт `{scap_backend.rs, sck_window.rs}` (ScreenCaptureKit).
- `crates/nexusvl-recorder/src/backend/linux.rs` ← порт `{portal_backend.rs}` (xdg-desktop-portal + PipeWire).
- `crates/nexusvl-recorder/src/backend/router.rs` ← порт `router.rs` (screen vs device dispatch).
- `crates/nexusvl-recorder/src/audio/{windows, macos, linux}.rs` ← порт `{wasapi_audio.rs, avf_device.rs, pulse_audio.rs, system_audio.rs, audio_forward.rs}`.
- `crates/nexusvl-recorder/src/encode/mod.rs` ← порт `{encoder.rs, hw_encoder.rs, hw_decoder.rs}` (ffmpeg-backed H.264 mux → mp4). Возможно переиспользовать `nexusvl-core/src/ffmpeg.rs` runner вместо своего кодека.
- `crates/nexusvl-recorder/src/session.rs` — довести state machine до реального capture→encode→finalize.
- `apps/desktop/src-tauri/src/recorder_cmds.rs` — `recorder_start`/`recorder_stop` направлять в native backend (когда Capptivo bin не сконфигурирован), иначе — sidecar (fallback).
- `apps/desktop/src/pages/Record.tsx` — picker sources (display/window), кнопка записи реально стартует native.
- `crates/nexusvl-core/src/recorder.rs` — `remember_recording` уже есть; добавить метаданные натива (display id, system_audio).

### Dependencies
- **После R0** (контракт/трейт). Платформенные крейты: `windows` (WGC), `screencapturekit`+`core-graphics` (macOS, capptivo использует `screencapturekit_sys`), `ashpd`/`pipewire` (Linux). Encoder: `ffmpeg` subprocess (как в NexusVL core) **или** порт hw_encoder.
- `?mock&rec` работает без этих крейтов (mock backend).

### Test gate
- Unit: `CaptureBackend` реализует `list_sources`/`start`/`stop` на `test_pattern.rs` (capptivo имеет `backend/test_pattern.rs` — синтетический источник, идеально для CI без TCC/дисплея).
- Integration: запись 3–5 сек test_pattern → валидный mp4 (`ffprobe`: duration, видео+аудио streams).
- `check-bundle` на каждой ОС; CI-build на macOS/ubuntu (capptivo CI — образец: `.github/workflows`).
- Real-VM: Windows/macOS/Linux запись реального экрана (DESIGN §14.8 — реальные VM обязательны для захвата).
- **Красный:** отключить audio mux → integration-тест ждёт audio-stream и падает.

### Risk
- 🔴 **Высокий:** три платформенных бэкенда — самый большой объём (WGC/SCK/portal каждый нетривиален). Mitigation: начать с **одной** ОС (macOS, т.к. dev-среда разработки Capptivo — macOS, проще всего), остальные — стабы `unavailable` под cfg; расширять по одной.
- 🔴 **TCC/разрешения** (macOS Screen Recording, Windows/Linux portal-диалог) — UX первого запуска. Mitigation: см. E1 (TCC onboarding) — обязательный сателлит R1.
- 🟠 **Кодек/перф:** hw vs sw, дроп кадров, синхронизация аудио/видео. Mitigation: ffmpeg-subprocess как безопасный дефолт; hw_encoder — оптимизация позже.
- 🟠 **Лицензия кода:** capptivo MIT → перенос в NexusVL ок, но сохранять attribution (THIRD_PARTY_NOTICES: «portions from Capptivo, MIT»).

---

## R2 — Region picker + microphone

**Цель:** выбор региона экрана (crop overlay) + захват микрофона (в дополнение к системному звуку из R1).

### Target files
- `crates/nexusvl-recorder/src/area.rs` ← порт `capptivo/src-tauri/src/recorder/{area_crop.rs}`, `area_picker.rs` (overlay-окно выбора региона). On NexusVL это — второе Tauri-окно или прозрачный overlay.
- `apps/desktop/src-tauri/src/area_picker.rs` (или в recorder_cmds) ← порт Tauri-обвязки `area_picker.rs`.
- `crates/nexusvl-recorder/src/audio/{cpal_mic.rs-equivalent}` ← порт `backend/cpal_mic.rs` (cpal≥0.17 — важно: 0.16 segfault на macOS 26+).
- `crates/nexusvl-recorder/src/{mic_devices.rs, mic_warm.rs}` ← порт (enumeration + предпрогрев BT-устройств).
- `crates/nexusvl-recorder/src/backend/{picker_sources.rs, window_prepare.rs}` ← порт (фильтр desktop-chrome из списка окон; macOS `SCShareableContent`).
- `apps/desktop/src/pages/Record.tsx` — UI выбора региона (overlay) + выбор микрофона (dropdown из `recorder_devices`).
- `apps/desktop/src-tauri/src/recorder_cmds.rs` — `recorder_area_pick`, `recorder_devices` (mic list).
- `model.rs` — `area: Option<Rect>` (уже есть!) + `mic: Option<MicSource>`.

### Dependencies
- **После R1** (нужен рабочий захват, в который применяем crop + добавляем mic-трек). `cpal` crate.
- Area picker overlay — переиспользовать существующий Tauri-механизм окон NexusVL (не новый фреймворк).

### Test gate
- Unit: `area_crop` математика (crop coords display-local, такие же как WGC/SCK source rects — capptivo `area_picker.rs` это подчёркивает).
- Unit: mic enumeration (`mic_devices`) возвращает список; `mic_warm` не падает на отсутствии устройств.
- Integration: запись cropped-региона `test_pattern` → mp4 с верным разрешением; mic-трек присутствует (test-tone).
- `?mock&rec`: выбор региона/мика в mock возвращает стаб и UI отражает.
- **Красный:** скормить crop за пределами экрана → тест валидации должен падать (а не тихо клипить).

### Risk
- 🟠 **Overlay-окно на Windows:** capptivo-комментарий «fullscreen dim WebViews freeze Windows» — известная боль. Mitigation: портировать их обход (click-through border, display-local coords).
- 🟠 **cpal BT-микрофоны:** capptivo явно уходит от SCK `captureMicrophone` (врёт sample rate, тишина на BT). Mitigation: держаться cpal≥0.17, как в оригинале.
- 🟡 Linux portal: crop-регион ограничен (portal даёт целый источник, не произвольный rect) — на Wayland это ограничение; mitigation: документировать (как capptivo: «compositor's dialog is the picker»).

---

## R3 — Camera (face-cam) + zoom + cursor FX

**Цель:** запись камеры (PiP), авто-зум (follow cursor), курсор-оверлей — «полировка» записи, как в Capptivo editor.

### Target files
- `crates/nexusvl-recorder/src/cursor.rs` ← порт `capptivo/src-tauri/src/cursor/mod.rs` (60Hz сэмплер → `cursor.json`, normalized 0..1; движение без TCC).
- `crates/nexusvl-recorder/src/camera_track.rs` ← порт `project/camera_track.rs` (нормализация face-cam; решить VP9/WebM→MP4 проблему — в нативном рекордере писать сразу MP4/H.264).
- **FX-движок** — ключевое решение: capptivo держит zoom/cursor/blur как **TS** (`src/engine/*.ts`: `zoomMotion.ts`, `videoZoomCrop.ts`, `smartFollowCursor.ts`, `cameraTransform.ts`, `gaussianBlur.ts`, `blurRegions.ts`, `roundedRect.ts`, `shadowSprite.ts`). Два пути:
  - **(a)** порт в Rust `nexusvl-recorder/src/fx/*` (чище, но большой объём);
  - **(b)** оставить FX в редакторе (post-hoc в Record/Library preview), а рекордер пишет raw + `cursor.json` — пост-обработка через ffmpeg-фильтры (zoompan/crop) в `nexusvl-core/src/ffmpeg.rs`.
  - **Рекомендация:** (b) для R3-MVP — рекордер пишет raw + cursor-трек, а zoom/cursor-burn через ffmpeg при экспорте (переиспользует `burn_filters`-подход). Полный live-FX движок — отдельный R (или 0.6+).
- `apps/desktop/src/pages/Record.tsx` — toggles camera/zoom/cursor (UI уже частично есть в mock).
- `apps/desktop/src-tauri/src/recorder_cmds.rs` — `recorder_camera_devices`, флаги в spec.

### Dependencies
- **После R1** (raw-запись) и, для crop-zoom, после R2 (регион). Camera capture — новая подсистема (CoreMediaIO/`nokhwa`/platform).
- ffmpeg zoompan/burn в core для пост-обработки.

### Test gate
- Unit: cursor-сэмплер (60Hz, normalized coords, graceful без click-events — capptivo `cursor/mod.rs`).
- Unit: camera_track нормализация (test: duration-less вход → решение; в нативном MP4 проблемы VP9 нет, но тест на регресс).
- Integration: raw-запись + `cursor.json` → ffmpeg-постобработка (zoompan по фокусным точкам) → mp4; визуальная проверка (кадр с зумом).
- `?mock&rec`: camera/zoom/cursor toggles в mock.
- **Красный:** cursor.json с точками вне [0,1] → нормализация-тест падает.

### Risk
- 🔴 **FX-объём огромный:** `src/engine/*.ts` — ~18 модулей с selfchecks (zoomMotion, blur, cameraTransform, smartFollow…). Порт целиком в Rust — недели. Mitigation: R3-MVP = raw + cursor-трек + ffmpeg-post (путь b); live-FX — отдельный milestone (0.6+).
- 🟠 **Camera capture:** нативная камера (CoreMediaIO/WASAPI-video/обход) — отдельная подсистема, не в R1.
- 🟡 **Sync:** camera-track vs screen-track дрейф — capptivo посвящает этому `camera_track.rs` (VP9 duration-less). В нативном MP4 проще, но нужен общий clock.

---

## R4 — Timeline / annotations live + project format + editor parity

**Цель:** живой редактор аннотаций (pen/highlighter/eraser/shape/text/arrow — как в Capptivo `src/annotation/`), формат проекта (`project.json` schemaVersion), паритет с Capptivo-редактором. Заменяет текущие упрощённые аннотации (text/box, `annotations.rs`).

### Target files
- `crates/nexusvl-core/src/recorder_project.rs` (новый) ← порт `capptivo/src-tauri/src/project/{model,store}.rs` — `project.json` с `schemaVersion=1`, атомарные записи (`.tmp`→fsync→rename), миграции. Заменить/дополнить таблицу `screen_recordings`.
- `crates/nexusvl-core/src/library.rs` — связь project↔asset (заменить/расширить `screen_recordings`).
- `crates/nexusvl-recorder/src/annotations.rs` — расширить с text/box до полного `AnnotationTool` (`pen|highlighter|eraser|shape|text`) по `capptivo/src/annotation/types.ts`; геометрия (hit-testing, eraser) по `geometry.ts`.
- `apps/desktop/src/pages/record/annotations/*` (новые компоненты) ← порт `capptivo/src/annotation/engine.ts` (canvas-движок: HIGHLIGHTER_ALPHA, text-metrics, resize handles).
- `apps/desktop/src/pages/library/*` — editor-parity: открыть project, отредактировать (trim segments `trimSegments.ts`, annotations), экспорт (`export_h264.rs`).
- `crates/nexusvl-core/src/ffmpeg.rs` — burn расширенных аннотаций (pen/shape/arrow) — сейчас `annotations.rs` делает drawtext/drawbox; добавить ASS-overlay для произвольных форм/текста.
- `apps/desktop/src-tauri/src/recorder_cmds.rs` — `recorder_project_{load,save,export}`.

### Dependencies
- **После R1** (нужен файл+метаданные). Опц. после R3-cursor (`cursor.json` в проекте). Зависит от решения R3 (raw+post vs live).
- `trimSegments.ts` (неразрушающий trim) — порт/релог.

### Test gate
- Unit: project schema round-trip + миграция (`SCHEMA_VERSION` bump seam — capptivo `run migrations on read`).
- Unit: annotation geometry (hit-testing, eraser stroke-removal — `geometry.ts` `eraserStrokeRemovals`).
- Integration: создать project → добавить аннотации (pen/shape/arrow/text) → сохранить → перезагрузить → экспорт burn → mp4 (ASS-overlay рисует формы).
- Editor parity: набор инструментов совпадает с Capptivo (select/pen/highlighter/eraser/shape/text × rect/ellipse/line/arrow).
- **Красный:** битый `project.json` → `load` восстанавливается/мигрирует, а не падает; тест на «no corruption».

### Risk
- 🟠 **Editor parity — большой UI-объём:** полный canvas-editor (инструменты, handles, eraser pixel/stroke) — существенная фронтенд-работа. Mitigation: MVP = инструменты из `types.ts` (pen/highlighter/shape/text + arrow), eraser — вторично; порт TS-движка 1:1 (уже с selfchecks).
- 🟠 **ASS-overlay для произвольных форм:** ffmpeg drawtext/drawbox не рисует стрелки/эллипсы — нужен ASS или растеризация. Mitigation: ASS-drawing или кадровый рендер через canvas→frames→ffmpeg.
- 🟡 **Формат-совместимость:** capptivo `project.json` — можно ли читать их проекты? (nice-to-have; миграция schemaVersion). Mitigation: не обязательно для MVP — свой формат, но schemaVersion-совместимый.

---

## Сводная таблица milestones

| R | Тема | Объём | Зависит от | Главный риск |
|---|---|---|---|---|
| **R0** | Recon/contract | S | — | over-versioning |
| **R1** | Screen+system-audio→mp4 | **XL** | R0 | 🔴 3 platform-backends |
| **R2** | Region picker+mic | M | R1 | overlay на Windows, cpal BT |
| **R3** | Camera+zoom+cursor FX | **XL** | R1(+R2) | 🔴 TS-FX движок огромен → MVP raw+ffmpeg-post |
| **R4** | Timeline/annotations+project | L | R1(+R3) | editor-parity UI объём, ASS-формы |

**Рекомендуемый порядок:** R0 → R1 (одна ОС, macOS-first, остальные стабы) → R2 → R3 (**MVP: raw+cursor+ffmpeg-post**, live-FX → 0.6+) → R4. Каждый шаг mock-first, `?mock&rec` доказывает UI без реального захвата.

## Лицензия / attribution

Capptivo — **MIT**. Портированный код допустим в AGPL-3.0 NexusVL. Обязательно:
- `THIRD_PARTY_NOTICES.md`: строка «Portions of the native recorder are adapted from Capptivo (MIT, SECHAK-AG/capptivo v1.0.4)».
- В шапках портированных файлов — ссылка на оригинал + MIT notice.

## Артефакты

| Файл | SHA-256 |
|---|---|
| `D:\nexus\reports\FORGE-wrecdecomp.md` | будет вычислен при сохранении |
| `D:\Temp\reports\FORGE-wrecdecomp.md` | копия |

Отчёт: `D:\nexus\reports\FORGE-wrecdecomp.md`
Копия: `D:\Temp\reports\FORGE-wrecdecomp.md`