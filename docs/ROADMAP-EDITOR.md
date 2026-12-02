# NexusVL — ROADMAP-EDITOR: editor/export engine (E0→E5) implementation plan

Status: **in progress** — E0+E1+E5-core+E2 в `master`; **E3-A в master** (`c5f7329` + review-fixes `35b7e18`), **E3-B код в master** (`35b7e18`, features `wgpu`/`glyphon` **OFF by default**), player-фичи **завершены** (`6dc6e65..1699b6b`+`105fd45`), annotations UI — **базовая панель в master** (`f689a14`, polish у SPARK).
Спеки `ARCH-wrec{editor,e0..e5}spec.md` + accept-чеклисты E0–E5 (t4/ARCH) сданы.
Базис: `docs/recorder/ARCH-wreceditor.md` (epic) + `ARCH-wrece0spec.md`…`ARCH-wrece5spec.md`
(6 спеку) + R1–R4 recorder contracts. Реализация — отдельный эпик, не часть recorder-core.
Собрано: 2026-12-02 (FORGE); статус-синк: 2026-12-02 (FORGE, W-DOCS-STATUS-SYNC); обновлено: 2026-12-02 (FORGE, W-ED-DOCS-SYNC-2).

> **NB по спекам:** отдельного `E1`-файла нет — **`ARCH-wrece0spec.md` покрывает E0+E1
> вместе** (заголовок «E0+E1 impl spec»). Остальные фазы: E2, E3, E4, E5 — свои файлы.

## 0. Что это

Нативный editor/export engine: рендерит `project.json + screen.mp4 + cursor.json +
camera.mp4 + annotations.json` в финальное видео — timeline-правки, cursor FX, zoom/follow,
раскладка камеры, фон/padding/shadow, captions/annotations — с **детерминированным
паритетом preview↔export**. Это «второй продукт» (Capptivo `engine/*` — референс, MIT
attribution). Отдельный crate, отдельные feature-флаги, не трогает recorder-ядро.

## 1. Фазы: scope / зависимости / оценка / DoD

Оценки — из overview `ARCH-wreceditor.md §7` (S/M/L/XL — относительный размер; XL = как
E4). Все фазы **читают канонические артефакты R4**, не лезут в recorder internals.

| # | Фаза | Оценка | Зависит от | Scope (сжато) | DoD |
|---|---|---|---|---|---|
| **E0** | ADR & contracts | **S-M** | R1–R4 contracts стабильны | `RenderDocument` schema v1; артефакт-контракт с R4; граница/имя crate + feature-флаги; license/attribution план | crate `nexusvl-editor-engine` собирается; RenderDocument v1 + compatibility resolver; **без wgpu/glyphon** |
| **E1** | Headless export MVP | **L-XL** | E0 | ffmpeg decode screen→frames; простые segments/cuts; простой композитор (screen + bg/padding + camera placement); ffmpeg encode + audio mux; CLI/bin + golden-тесты | headless MP4 из R4 project dir (screen-only и screen+annotations); multi-segment trim/cut в MVP; CLI validate/build/export; **без wgpu/glyphon/live-preview** |
| **E2** | Cursor + zoom FX | **L** | E1 | loader `cursor.json` v1; smoothing/resample к output-fps; cursor sprite/форма в headless export; zoom-follow/keyframes + deadzone/speed limits; click pulse/highlight (если есть click data) | cursor overlay + опц. zoom-follow **без wgpu**; click pulses при Down/Up; Move-only чисто; ffmpeg-gated smoke (cursor/zoom/no-cursor/cut) |
| **E3** | Annotations/captions в GPU-композиторе | **M-L** | E1 (E2 желательно) | GPU-путь оверлеев (text/box/highlight/arrow MVP); `glyphon` текст; caption-импорт SRT/ASS-minimal → внутренняя модель; **fallback на ASS** для legacy/unsupported | с `wgpu+glyphon` headless export рендерит supported kinds + captions; без GPU — fallback ASS/skip с явными warning+report; тесты импорт/remap + GPU-gated smoke + fallback |
| **E4** | Live preview parity | **XL** | **E3** (потребляет контракт, не переопределяет) | PreviewSession (play/pause/seek/scrub/step); FrameCache API + LRU/window eviction (maxFrames/maxBytes); playback clock + A/V sync; **GPU preview surface** в Tauri window/webview + RGBA-bitmap fallback; perf/memory caps | open/play/pause/seek/scrub/step/close детерминированы; cache bounds; GPU surface attach/resize/detach + fallback задокументирован; **тот же** RenderDocument/timeline/E3-композитор; degrade-ladder против unbounded роста |
| **E5** | Polish / export presets | **M-L** | E1–E4 (полирует export поверх) | preset-модель + built-in каталог; качество/энкодер (hw если safe, иначе sw fallback); job lifecycle progress/cancel/retry + safe-failure; metadata + thumbnails; social aspect ratios/layout templates | preset → детерминированные effective settings; hw auto → sw fallback с report; progress/cancel/retry без partial-файлов; metadata + thumbnail; social aspect; тесты presets/fallback/cancel/retry/layout |

## 2. Граф зависимостей (что последовательно, что параллелится)

```
E0 (contracts) ──► E1 (headless export MVP)
                      ├──► E2 (cursor+zoom, headless)   ── параллелится с E3 после E1
                      └──► E3 (GPU annotations/captions)
                                └──► E4 (live preview parity)   ── строго после E3
E5 (polish/presets) ── поверх E1–E4, можно частично начинать после E1
```

- **Последовательно (жёстко):** **E0 → E1**. E1 нельзя без контракта; E0/E1 — база.
- **Строго последовательно:** **E3 → E4** (E4 §1 «consumes E3, not redefine»: тот же
  Compositor/TimelineResolver/RenderDocument; preview = export-контракт).
- **Параллелится:** **E2 ∥ E3** после E1 — разные поверхности (E2 = cursor overlay без
  wgpu; E3 = GPU-композитор). E2 не зависит от wgpu, E3 — зависит → можно вести
  одновременно двумя треками (E2 headless vs E3 GPU).
- **Частично параллелится:** **E5** — preset/catalog/metadata-часть можно начать сразу
  после E1; cancel/retry-progress и layout полностью — после E2/E3.
- **E4 — самый тяжёлый (XL)**: нужен E3-композитор + интеграция GPU-surface с Tauri
  window/webview (платформенный слой в desktop-аппе).

## 3. Ключевые технические решения/риски (из overview §8)

- **Не big-bang порт.** Старт с headless export (E1) — детерминизм прежде preview.
- **GPU-зависимости — только с E3**, не раньше: E0/E1/E2 собираются **без** wgpu/glyphon
  (важно для build time/size и тестируемости). С E3 они **объявлены optional в `Cargo.toml`**
  (`35b7e18`), но feature **off by default** → фактическая сборка E0–E2/E5 не тянет GPU
  (см. §4).
- **Паритет:** один RenderDocument/TimelineResolver/Compositor для preview и export;
  расхождения сверх задокументированного degrade = баг.
- **Портируемость GPU:** wgpu backends (DX12/Metal/Vulkan/GL) + драйверные баги —
  тестировать на 3 платформах.
- **Decode/seek:** frame-accurate seek через ffmpeg sidecar — нетривиально (риск E2/E4).
- **License hygiene:** Capptivo-inspireed код (MIT) → attribution (см. §4).

## 4. Licensing: GPU-стек редактора (объявлен, off by default)

GPU-путь (E3/E4) **вводит новые Rust-крейты**. С `35b7e18` они **уже объявлены** в
`crates/nexusvl-editor-engine/Cargo.toml` как **`optional`, off by default** (feature
`wgpu`/`glyphon` выключены; desktop-фича не включает → в релизную сборку не попадают).

| Crate | Где в спеке | Лицензия (факт) | Статус |
|---|---|---|---|
| **wgpu** (30.0.2) | overview §4.2; E3/E4 | MIT OR Apache-2.0 | ✅ объявлен optional (E3-B, `35b7e18`) — **off by default** |
| **glyphon** (0.12.0) | overview §4.2; E3 | MIT OR Apache-2.0 OR Zlib (транзитивы `cosmic-text`/`swash`/`fontdb`) | ✅ объявлен optional — **off by default** |
| **naga** / **cosmic-text** / **swash** / **fontdb** / **self_cell** (транзитивно) | косвенно | MIT/Apache-2.0/Zlib; `self_cell` = `Apache-2.0 OR GPL-2.0-only` (берём Apache) | ✅ резолвятся в `Cargo.lock`, не в сборке |
| **pollster** (0.4), **bytemuck** (1.25) | E3 (wgpu init/buffers) | Apache-2.0/MIT; Zlib OR Apache-2.0 OR MIT | ✅ объявлены optional — **off by default** |
| GPU-surface integration (raw-window-handle / winit-class, точное имя в E4 не зафиксировано) | E4 §6.1 «native child window/handle» | TBD | ⏳ planned (E4) — имя не задано в спеке |
| **png**-кодек (thumbnails/E5) | E5 | MIT/Apache-2.0 | ⏳ planned |

- **Сейчас в `licenses/rust-crates.md`**: wgpu/glyphon **ОТСУТСТВУЮТ** — **корректно**:
  фича off → крейты не в сборке; `gen-licenses.py` читает `cargo tree -e normal` per-target.
- **Copyleft-аудит субдерева wgpu+glyphon (163 пакета):** GPL-only / LGPL / MPL **нет**;
  единственный GPL-тег — `self_cell` (dual, берём Apache-2.0). Проект **AGPL-3.0-or-later**
  + Rust статическая линковка ⇒ GPL-only крейт был бы несовместим; dual/OR — безопасны
  (элект permissive). Правило в `licenses/README.md`: отклонять GPL/LGPL/AGPL/SSPL-only.
- **Draft-notices** для wgpu/glyphon/pollster/bytemuck — **HTML-комментированы** в
  `THIRD_PARTY_NOTICES.md` §2, ждут включения фичи в релизе. При включении: `python3
  scripts/gen-licenses.py` → перенести строки из комментария в таблицу; +≈56 крейтов
  (все permissive).
- **Capptivo engine reference** — MIT: заголовки-attribution на портированных файлах
  (как `FORGE-wrecattr` для recorder); отмечено в E0 license-плане.

## 5. Порядок внедрения (рекомендация)

1. **E0** (contracts) — ✅ **в master** (`ff4b7d9`): crate + RenderDocument v1 + resolver,
   без GPU deps.
2. **E1** (headless export MVP) — ✅ **в master** (`519d38a`): детерминированный MP4 из
   R4-проекта, CLI, атомарный ffmpeg-export. Это «фундамент паритета».
3. **E5-core** (presets/encoder probe/jobs/metadata/thumbnail) — ✅ **в master**
   (`30d4dd4`): политировал export поверх E1 (preset-каталог, `encoder_probe`,
   export-jobs, metadata/thumbnail, C4 report). Полный E5 (layout/social) — ещё нет.
4. **E2** (cursor+zoom, headless) — ✅ **в master** (`10f4e6d`): `cursor/` (loader,
   smooth, shape, pulse) + `zoom/` (follow, keyframes, bounds) + `export/cursor_overlay.rs`
   и `export/zoompan.rs`. Без wgpu.
5. **E3 ∥ player** — **E3-A в master** (`c5f7329`, review-fixes `35b7e18`: HIGH letterbox,
   MED паника/ASS-инъекция, E2-CROP), **E3-B код в master** (`35b7e18`, `gpu/` +
   `gpu_overlay.rs`; features `wgpu`/`glyphon` **OFF by default**). Полный E3-B паритет-ревью
   ещё впереди. Это первый момент, где **объявлены** wgpu+glyphon (optional) → см. §4.
   Параллельно UI-трек плеера **завершён** (`6dc6e65..1699b6b`+`105fd45`: player page, trim,
   silence-scan→cut, per-track audio, mute, waveform, glue); annotations UI — **базовая панель
   в master** (`f689a14`), polish у SPARK.
6. **E4** (live preview) — строго после E3; самый тяжёлый (surface+Tauri).
7. **E5** (layout/social + polish) — поверх E1–E5-core; финализация после E2–E4.

## 6. Definition-of-done эпика (сквозное, из overview §9)

- headless export даёт детерминированный MP4 из project-artifacts; — ✅ E1
- trim/cut-сегменты и раскладка камеры соответствуют timeline проекта; — ✅ E1
- cursor/zoom FX рендерятся из `cursor.json` без webview-рантайма; — ✅ E2
- export и preview используют **один** document-контракт; — 🟡 контракт один (E0), preview (E4) — впереди
- hw-энкодер опционален, sw-fallback всегда работает при наличии ffmpeg; — ✅ E5-core (`encoder_probe`)
- для R4-MVP полный wgpu-engine не нужен; ASS-export — fallback до завершения E3. — ✅ ASS-путь E1 жив; E3-A captions/annotations ASS-путь в master (`c5f7329`+`35b7e18`); E3-B GPU — off by default с honest ASS-fallback
- in-player правка (trim/silence/audio/mute) поверх R4-артефактов; — ✅ UI-трек `6dc6e65..1699b6b`
## 7. Статус (2026-12-02, W-ED-DOCS-SYNC-2)

| Фаза | Статус | Базис в `master` |
|---|---|---|
| **E0** (contracts) | 🟢 **в master** | `ff4b7d9` — crate `nexusvl-editor-engine`, RenderDocument v1 + resolver, ADR-E0-001…005 |
| **E1** (headless export) | 🟢 **в master** | `519d38a` — ffmpeg MP4 из R4-проекта, trim/cut, ASS-вжигание, атомарный export, CLI |
| **E2** (cursor+zoom) | 🟢 **в master** | `10f4e6d` — `cursor/` (loader/smooth/shape/pulse), `zoom/` (follow/keyframes/bounds), `cursor_overlay.rs` + `zoompan.rs`; без wgpu. Ниты E2-CROP/**E2-PAD закрыты** в `35b7e18`+`bb8b875` |
| **E3-A** (annotations/captions data path) | 🟢 **в master** | `c5f7329` — loader/layout, SRT/ASS import/normalize/remap, subtitles burn, CLI captions import, N1/N2/F1/D7; CODEX-фиксы в `35b7e18` |
| **E3-B** (GPU compositor) | 🟡 **код в master, off by default** | `35b7e18` — `gpu/` (CPU prim tess + headless wgpu device + glyphon TextStack), `gpu_overlay.rs` (RGBA→qtrle .mov→ffmpeg overlay, ASS-fallback); deps `wgpu`/`glyphon` optional OFF. Полный паритет-ревью впереди |
| **Player / правка в плеере** | 🟢 **DONE (UI-трек)** | `6dc6e65..1699b6b`+`105fd45` — player page+trim+silence+audio+mute+waveform+glue (`docs/PLAYER-GUIDE.md`) |
| **Annotations UI** | 🟢 **база в master, polish у SPARK (UI-трек)** | `f689a14` — панель аннотаций в `Editor.tsx` + `recorder_cmds.rs` |
| **E4** (live preview) | ⚪ planned (строго после E3) | — |
| **E5-core** (presets/polish) | 🟢 **в master** | `30d4dd4` — preset-каталог, `encoder_probe`, export-jobs, metadata/thumbnail, C4 report |
| **E5** full (layout/social) | ⚪ pending (поверх E5-core) | не входит в E5-core |

**Accept-чеклисты (t4/ARCH) для всех фаз сданы:** `ARCH-wede0accept`, `wede1accept`,
`wede2accept`, `wede3accept`, `wede4accept`, `wede5accept` + self-check `wede5coreaccept`
(в `D:\nexus\reports\`). E3 impl-spec `ARCH-wede3implspec.md` — DEVIN-ready.

**Блокеров от recorder-core нет:** R1–R4 контракты стабильны и задеплоены (flip `0bc0ec2`,
теперь default-on Windows). Единственная внешняя зависимость для E3+ — GPU-стек
(wgpu/glyphon): **deps объявлены** (`35b7e18`, optional OFF), лицензии проверены
(субдерево permissive, draft-notices в `THIRD_PARTY_NOTICES.md` §2). Остаётся включить
фичу в релизной сборке → `gen-licenses.py` + активировать notices (build-size/лицензии —
отдельный шаг в момент включения).
