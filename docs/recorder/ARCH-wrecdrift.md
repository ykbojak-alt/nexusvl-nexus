# ARCH W-REC-DRIFT-AUDIT — реализованный код vs design docs / contract

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Код не изменялся.  
Аудит: `crates/nexusvl-recorder` + `apps/desktop/src-tauri/src/recorder_native.rs` на диапазоне `ebaf4ac..37484f0` (16 файлов, +4005/-8) против `docs/release/RECORDER-NATIVE-CONTRACT.md` и `reports/ARCH-wrecr{1,2,3,4}design.md`.

## Verdict

Реализация **в целом следует** R1-R4 design intent, но есть дрейф имён/сигнатур/полей и несколько мест, где дизайн описывает более широкий/другой API, чем реализованный код. **UX/contract/docs обязаны отражать реализованный контракт**; код менять под старые формулировки design docs не нужно, кроме случаев, где дрейф является багом (отмечены отдельно).

Легенда: **[DOC]** обновить docs/contract/UX; **[CODE?]** решить сознательно, возможно код; **[OK]** совпадает/совместимо; **[DEFERRED]** в дизайне, не реализовано в этом диапазоне.

## 1. Contract doc drift (`docs/release/RECORDER-NATIVE-CONTRACT.md`)

| Область | Contract говорит | Код сейчас | Статус |
|---|---|---|---|
| Status header | "R0 contract frozen..., no platform backends yet" | R1-R4 реализованы: WGC backend, encoder, pipeline, cursor, project store, camera ingest, ASS export | **[DOC]** Обновить статус/intro; оставить R0 как исторический слой, добавить R1-R4 фактический статус. |
| Layers diagram | `CaptureSession` + `recorder_config` stubs | Реально есть `session.rs` (CaptureSession) и `pipeline.rs` (NativePipeline/NativeSession) — два разных пути; desktop commands используют NativePipeline/native slot для native path | **[DOC]** Диаграмму расширить: sidecar/RecorderSlot path и native/NativePipeline path; не удалять CaptureSession, но объяснить роль. |
| `CaptureBackend.request_permission` | `Result<()>` в contract | Код: `fn request_permission(&self) -> Result<()>` (`backend/mod.rs:191`) | **[OK]**. |
| `CaptureBackend` methods | `name,is_supported,has_permission,request_permission,list_sources,list_devices,list_microphones,start` | Совпадает. Нет `sources_changed` из R1 design §3.2 | **[OK/DOC]** `sources_changed` был design proposal, не contract; если нужен, оформить как будущий additive. |
| `CaptureHandle` fields | `width,height,fps,frames,audio?,mic?,dropped,notice?,epoch,stop()` | Код: `audio`, `mic`, `dropped: Arc<AtomicU64>`, `notice`, `epoch`, `capture_rect: Option<Rect>`, `capture_scale: f64`, `stop: Option<Box<...>>`; нет `tracks_cursor` | **[DOC]** Контракт должен включить `capture_rect/capture_scale` (R3) и явно назвать `dropped` (не `dropped_frames` в handle; метод/статистика могут отличаться). |
| `RawFrame/RawAudio` | RawAudio "interleaved PCM" | Код: `RawAudio.data` f32le interleaved, `sample_rate`, `channels`, `timestamp: Duration` (`backend/mod.rs:59`) | **[DOC]** Уточнить "interleaved f32 LE PCM". |
| `recorder_sources` R0 behavior | stub `supported:false,native:false,...` | Contract уже имеет Desktop wiring section, но верхняя таблица команд всё ещё показывает R0 stub как текущее поведение | **[DOC]** Таблицу команд привести в соответствие Desktop wiring/R1-R4. |
| Versioning | `SCHEMA_VERSION = 1`, TS mirrors in `apps/desktop/src/lib/types.ts` | Код: `SCHEMA_VERSION=1` в `model.rs`; RecordingSpec имеет `schema_version` serde default + legacy compat | **[DOC]** Проверить TS mirrors на новые поля: `cameraFile/cameraOriginalFile/cameraNormalized`, project manifest/editorState, annotations doc, cursor track. |

## 2. R1 design drift (`ARCH-wrecr1design.md`)

| Design | Реализация | Drift | Action |
|---|---|---|---|
| `CaptureBackend.request_permission() -> bool` | `Result<()>` | Сигнатура отличается | **[DOC]** Дизайн устарел; контракт/код используют `Result<()>`. UX должен обрабатывать error. |
| `CaptureHandle` names: `system_audio`, `mic_audio`, `dropped_frames`, `scale_factor`, `tracks_cursor` | `audio`, `mic`, `dropped`, `capture_scale`, нет `tracks_cursor` | Имена/поля расходятся | **[DOC/CODE?]** Внутренний Rust API; менять код дорого/не нужно. Документировать фактические имена. `tracks_cursor` выражен через `capture_rect.is_some()`/pipeline logic — стоит задокументировать. |
| `CaptureHandle.capture_rect: CaptureRect`, `scale_factor: f64` | `capture_rect: Option<Rect>`, `capture_scale: f64` | Тип optional, имя scale отличается | **[DOC]** Optional важен: backend без geometry возвращает None, cursor track пустой/graceful. |
| `sources_changed() -> Option<Receiver<SourcesChangedEvent>>` в trait | Отсутствует | Не реализовано | **[DEFERRED/DOC]** Design proposal; не в контракте. Добавить только если появится реальная потребность. |
| `RecorderState::Preparing/Countdown/Paused/Error{...}` rich | `session.rs`: `Idle, Prepare, Recording{started_at}, Finalizing, Failed{message}` | Имена/варианты проще | **[DOC]** Session.rs — Tauri-free state machine; не совпадает с design sketch буквально. `Prepare` vs `Preparing`, нет Paused/Countdown/Error. UX не должен обещать паузу/обратный отсчёт как recorder-core state. |
| `RecorderEvent` (StateChanged/Elapsed/Level/Warning/Interrupted/Error/Completed) | Нет единого event enum в recorder crate; desktop commands возвращают status/value | Событийная модель не материализована как design enum | **[DEFERRED/DOC]** Не считать реализованным API. |
| `RawFrame.data: Vec<u8>`; design noted pool/reuse possible | `Vec<u8>` | Совпадает | **[OK]**. |
| `AudioTap`/PCM lanes, ffmpeg mux | Реализовано в `encoder.rs`/`pipeline.rs` | Совпадает по intent | **[OK]**. |
| `libx264 veryfast crf23`, frag MP4 | Реализовано: `libx264_encoder()`, `+frag_keyframe+empty_moov+default_base_moof` | Совпадает | **[OK]**. |
| HW probe `pick_encoder` | Реализовано под feature `hw-encode`; order nvenc/hevc_nvenc/qsv/amf | Совпадает с CODEX/contract | **[OK]**. |
| `find_ffmpeg` env `NEXUSVL_FFMPEG` | Реализовано | Совпадает | **[OK]**. |
| Module layout: `native/controller.rs, types.rs, encoder/ffmpeg.rs, hw_probe.rs, backend/router.rs, sync/mod.rs, cursor/mod.rs` | Фактически: `backend/mod.rs`, `encoder.rs`, `pipeline.rs`, `session.rs`, `cursor.rs`, `camera.rs`, `ass.rs`, `project.rs`, platform files under `backend/windows/*` | Структура проще/плосче | **[DOC]** Design layout был ориентиром; docs должны ссылаться на реальные модули. Не рефакторить ради соответствия. |

## 3. R2 design drift (`ARCH-wrecr2design.md`)

| Design | Реализация | Drift | Action |
|---|---|---|---|
| `CaptureCrop`/`CaptureAreaSelection` types, area picker commands `pick_capture_area/complete_area_pick/cancel_area_pick/show_area_frame_guide/hide_area_frame_guide` | В recorder crate: crop живёт как `model::Rect` в `RecordingSpec.area`/`CaptureConfig.crop`; WGC slices frames. Desktop picker commands не видны в `recorder_cmds.rs` grep | UI/command layer частично/не реализован в audited range | **[DEFERRED/DOC]** Backend crop есть; overlay picker UX/commands — отдельный фронт/desktop scope. Документировать, что backend уже принимает `area`, но picker UI/guide cmds могут быть не готовы. |
| Mic warm/cool: `warm_microphone/cool_microphone`, `MicSelection`, stable IDs, label fallback | Нет явных warm/cool API в recorder core; Windows audio opens default input/output on start. `list_microphones()` есть | R2 warm-up/capabilities не реализованы как design API | **[DEFERRED/DOC]** Не обещать warm/cool/device-stable selection beyond current `micDeviceId` field. |
| Permission model `RecorderPermissions`, `recorder_check_permissions/request/open_settings/relaunch/platform_capabilities` | Не видно в audited recorder core/cmds | Не реализовано | **[DEFERRED/DOC]** R2 permission UX — design only; до реализации UX/docs не должны описывать эти commands как существующие. |
| `can_pick_area/can_enumerate_sources/can_track_cursor/can_capture_system_audio/can_capture_microphone/can_exclude_overlays/needs_restart_after_permission` | Нет capabilities struct | Не реализовано | **[DEFERRED]**. |
| CaptureConfig proposed `capture_microphone, microphone_device_id, microphone_label` | Фактически `microphone: bool, mic_device_id: Option<String>` + `show_cursor/system_audio/quality/crop/fps/source_id` (`backend/mod.rs`) | Имена проще, нет label fallback | **[DOC]** Документировать фактические поля. Label fallback — future enhancement. |

## 4. R3 design drift (`ARCH-wrecr3design.md`)

| Design | Реализация | Drift | Action |
|---|---|---|---|
| `CursorSample {t,x,y,kind,shape}`; `CursorKind Move/Down/Up`; `CursorShape` enum | Совпадает в `cursor.rs` | Совпадает | **[OK]**. |
| `CursorTrack {version,capture_rect,scale_factor,samples}` | Совпадает | Совпадает | **[OK]**. |
| 60Hz sampler, atomic `cursor.json.tmp` -> rename | Реализовано, `SAMPLE_HZ=60.0`, `write_track` atomic | Совпадает | **[OK]**. |
| Clicks "movement+shape R3, clicks R3.1 with explicit permission" | Реализовано движение+shape; click events нет | Совпадает с MVP | **[DOC]** Явно в limitations/UX: клики не записываются. |
| Camera MVP: `getUserMedia` bubble + normalize to canonical `camera.mp4` | Реализован backend ingest/normalize (`camera.rs`) + `ProjectStore::attach_camera` + `recorder_camera_ingest` cmd; live bubble capture — frontend scope | Частично | **[DOC]** Backend ingest готов; live camera capture UX зависит от desktop/frontend. |
| `camera_offset_ms` in meta | Реализовано: `ProjectMeta.camera_offset_ms`, `attach_camera(..., offset_ms)` | Совпадает | **[OK]**. |
| Normalized `camera.mp4` faststart H.264/AAC; raw preserved | Реализовано: `ingest_camera` transcodes, source kept, idempotent | Совпадает | **[OK]**. |
| Artifact layout `recording/ screen.mp4, system.pcm/mic.pcm, cursor.json, camera.*` | Project layout: `projects/<id>/screen.mp4,camera.mp4,cursor.json,annotations.json,meta.json,project.json,thumbnail.jpg`; temp pcm in `.rec-*` work dir | Близко, но проектная структура R4 стала канонической | **[DOC]** Документировать project-dir layout как canonical; `.rec-*` — transient. |
| `CameraCaptureBackend` native interface R3.1/R4 | Не реализовано | Отложено | **[DEFERRED]**. |

## 5. R4 design drift (`ARCH-wrecr4design.md`)

| Design | Реализация | Drift | Action |
|---|---|---|---|
| Project manifest `schemaVersion=1` with source/capture/files/timeline/editorState | Реализовано в `project.rs` | Совпадает по форме | **[OK]**. |
| `ProjectMeta` has width/height/fps/duration/frames/scale/cameraOffset/audio/encoder | Реализовано + добавлены `camera_file,camera_original_file,camera_normalized` | Additive расширение | **[DOC]** Контракт/TS mirrors должны включать новые camera meta fields. |
| Atomic writes tmp+fsync+rename; manifest_write lock | Реализовано (Capptivo pattern) | Совпадает | **[OK]**. |
| `ProjectStore` API proposed: `create,load,project_dir,write_recording_stub,finalize_recording,update_project,save_editor_state,save_annotations,load_annotations` | Фактически есть `create,load,project_dir,update_project,save_editor_state,save_annotations,load_annotations,save_meta,load_meta,attach_camera,wrap_file,finalize_native` | Имена/набор отличаются (`finalize_native` вместо `finalize_recording`, нет `write_recording_stub`, добавлены meta/camera/wrap) | **[DOC]** Обновить design/contract на реальный API. Не переименовывать без необходимости. |
| `annotations.json` normalized 0..1, kinds text/box/highlight/arrow | Реализовано: `ProjectAnnotation` normalized coords, kinds Text/Box/Highlight/Arrow | Совпадает; highlight/arrow export-degraded | **[DOC]** Явно указать: highlight/arrow сохраняются, но ASS burn-in MVP пропускает их. |
| ASS-overlay export via ffmpeg | Реализовано: `ass.rs` + `recorder_export_annotations` cmd | Совпадает с FORGE cut | **[OK]**. |
| Timeline MVP: trim/cut segments, enable/disable | Модель есть (`TimelineSegment.enabled`); editor UI/segment ops — не в audited recorder core | Data model есть, UI/ops частично вне scope | **[DOC]** Не обещать полный editor UX пока нет UI. |
| `editor_state.json` optional or embedded | Реализовано embedded `editorState` в `project.json` | Совпадает с допустимым вариантом | **[OK]**. |
| Migration seam: 0->1 defaults, >1 error | `PROJECT_SCHEMA_VERSION=1`, manifest serde defaults; migration behavior нужно подтвердить в `load/migrate` коде | **[DOC/CODE?]** Проверить явный `migrate()` path и hard error на >1. |
| `write_recording_stub` | Не найден как API | Отсутствует | **[DOC]** Убрать из ожидаемого API или пометить deferred. |

## 6. Specific name/signature/number drift to reflect in docs

- **`CaptureHandle` fields:** `audio/mic/dropped/capture_rect/capture_scale/epoch/notice/stop` (actual) vs `system_audio/mic_audio/dropped_frames/scale_factor/tracks_cursor` (design).
- **`CaptureBackend.request_permission`:** `Result<()>` (actual/contract) vs `bool` (R1 design).
- **`SessionPhase` names:** `Prepare` (actual) vs `Preparing` (design); no `Countdown/Paused`.
- **Cursor schema:** `CURSOR_TRACK_VERSION = 1`, `CursorTrack {version,captureRect,scaleFactor,samples}` — OK, but docs should mention shape is optional and clicks absent in MVP.
- **Project meta additive fields:** `cameraFile`, `cameraOriginalFile`, `cameraNormalized` — must be in TS mirrors/contract.
- **Project store API:** `finalize_native`, `attach_camera`, `load_meta/save_meta`, `wrap_file` — actual names.
- **Recorder commands present:** `recorder_sources, recorder_config, recorder_start/stop/status, recorder_export_annotations, recorder_camera_ingest, ...` (see `recorder_cmds.rs`).
- **R2 commands absent in audited cmds:** `pick_capture_area/complete_area_pick/cancel_area_pick/show_area_frame_guide/hide_area_frame_guide`, mic warm/cool, permission/settings/relaunch/capabilities — do not document as implemented.
- **Quality presets:** `balanced=8 Mbps, high=20 Mbps` (contract) — OK.
- **Audio caps:** frame channel 8, audio channel 1024 (code) — OK.
- **Cursor sample rate:** 60Hz (`SAMPLE_HZ=60.0`) — OK.
- **Crop space:** display-local logical points scaled by monitor DPI; window-local physical px scale 1.0 — backend behavior must be documented clearly.

## 7. UX/Contract docs that must be updated (not code)

1. **`docs/release/RECORDER-NATIVE-CONTRACT.md`**: update status, layers, command table, CaptureHandle field names/additions, RawAudio f32le detail, R1-R4 actual module/feature map, TS mirror note for new project/camera/meta fields.
2. **`docs/RECORDER-LIMITATIONS.md`**: reflect actual MVP: cursor movement+shape no clicks; camera ingest backend exists but live bubble/native camera capture may be partial; R2 picker/warm/permission commands not all present; highlight/arrow annotations stored but ASS export skips; project-dir canonical layout.
3. **`docs/ROADMAP-RECORDER.md`**: already partially updated; ensure command/API claims match reality (no warm/cool/permission command claims unless implemented).
4. **Frontend TS mirrors** (`apps/desktop/src/lib/types.ts`): verify/add `cameraFile/cameraOriginalFile/cameraNormalized`, project annotation doc types, cursor track types, export/ingest command response shapes.
5. **Design docs in reports**: treat as historical design intent; add "as-built drift" note or keep this audit as the canonical delta.

## 8. Risks if docs stay stale

- Frontend/UX may call non-existent R2 commands (area picker complete/cancel, mic warm/cool, permission capabilities).
- TS types may miss additive project meta fields, causing silent drops or type drift.
- Users/docs may promise clicks/paused recording/live-FX/editor parity not present in MVP.
- Integrators may assume `CaptureHandle.system_audio/mic_audio/dropped_frames` names from design.

## Bottom line

Код R1-R4 в основном реализует design intent, но **docs/contract отстали от фактических имён, полей и границ MVP**. Главный дрейф: CaptureHandle naming/fields, R2 command/permission/warm-up surface (design-only), ProjectStore API naming, additive camera meta fields, и contract header/command table всё ещё R0-centric. Исправлять нужно docs/UX/TS mirrors, не переписывать рабочий код под старые design sketches.