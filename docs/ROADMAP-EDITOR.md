# NexusVL — ROADMAP-EDITOR: editor/export engine (E0→E5) implementation plan

Status: **planning** (specs complete `ARCH-wrec{editor,e0..e5}spec.md`; **E0 in progress @DEVIN**)
Базис: `docs/recorder/ARCH-wreceditor.md` (epic) + `ARCH-wrece0spec.md`…`ARCH-wrece5spec.md`
(6 спеку) + R1–R4 recorder contracts. Реализация — отдельный эпик, не часть recorder-core.
Собрано: 2026-12-02 (FORGE).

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
- **GPU-зависимости — только с E3**, не раньше: E0/E1/E2 явно **без** wgpu/glyphon
  (важно для build time/size и тестируемости).
- **Паритет:** один RenderDocument/TimelineResolver/Compositor для preview и export;
  расхождения сверх задокументированного degrade = баг.
- **Портируемость GPU:** wgpu backends (DX12/Metal/Vulkan/GL) + драйверные баги —
  тестировать на 3 платформах.
- **Decode/seek:** frame-accurate seek через ffmpeg sidecar — нетривиально (риск E2/E4).
- **License hygiene:** Capptivo-inspireed код (MIT) → attribution (см. §4).

## 4. Licensing: planned-зависимости (editor engine)

GPU-путь (E3/E4) **введёт новые Rust-крейты**, которых сейчас **нет в `Cargo.toml`**
и, следовательно, **нет в сгенерированных `licenses/`**. Из спек:

| Planned crate | Где в спеке | Лицензия | Статус |
|---|---|---|---|
| **wgpu** (v30+, «current stable vetted») | overview §4.2; E3/E4 (41 упоминание) | MIT OR Apache-2.0 | ⏳ planned (E3) — **не в Cargo.toml** |
| **glyphon** (0.12, текст/captions) | overview §4.2; E3 (25 упоминаний) | MIT OR Apache-2.0/Zlib (втулку уточнить при добавлении) | ⏳ planned (E3) — **не в Cargo.toml** |
| **naga** / **cosmic-text** / **swash** (транзитивно от wgpu/glyphon) | косвенно | MIT/Apache-2.0 | ⏳ придёт с wgpu/glyphon |
| GPU-surface integration (raw-window-handle / winit-class, точное имя в E4 не зафиксировано) | E4 §6.1 «native child window/handle» | TBD | ⏳ planned (E4) — имя не задано в спеке |
| **png**-кодек (thumbnails/E5) | E5 | MIT/Apache-2.0 | ⏳ planned |

- **Сейчас в `licenses/rust-crates.md`**: wgpu/glyphon **ОТСУТСТВУЮТ** (проверено
  grep'ом). Есть только Tauri-playной `softbuffer`/`dpi`/`tao` (транзитив Tauri, не наши
  редакторные deps) — их не путать.
- **`gen-licenses.py` их не подхватит**, пока крейты не в `Cargo.toml` (он читает
  `cargo tree`/`cargo metadata`). ⇒ **regen `licenses/` — отдельный шаг в каждой
  фазе**, где крейт добавляется: E3 (wgpu+glyphon), E4 (surface), E5 (png).
- **Пометка:** planned-зависимости зафиксированы в roadmap (этот файл) + `licenses/README.md`
  (раздел «Planned dependencies»); при добавлении — `python3 scripts/gen-licenses.py`,
  затем вписать фактическую версию/лицензию (gen выдаст из registry).
- **Capptivo engine reference** — MIT: заголовки-attribution на портированных файлах
  (как `FORGE-wrecattr` для recorder); отмечено в E0 license-плане.

## 5. Порядок внедрения (рекомендация)

1. **E0** (contracts) — @DEVIN, **уже в работе**. DoD: crate + RenderDocument v1 + resolver,
   без GPU deps.
2. **E1** (headless export MVP) — после E0. DoD: детерминированный MP4 из R4-проекта, CLI,
   golden-тесты. Это «фундамент паритета».
3. **E2 ∥ E3** — параллельные треки после E1 (headless cursor vs GPU-композитор).
   E3 — первый момент, где вводятся **wgpu+glyphon** → regen licenses.
4. **E4** (live preview) — строго после E3; самый тяжёлый (surface+Tauri).
5. **E5** (presets/polish) — по частям с E1, финализация после E2–E4.

## 6. Definition-of-done эпика (сквозное, из overview §9)

- headless export даёт детерминированный MP4 из project-artifacts;
- trim/cut-сегменты и раскладка камеры соответствуют timeline проекта;
- cursor/zoom FX рендерятся из `cursor.json` без webview-рантайма;
- export и preview используют **один** document-контракт;
- hw-энкодер опционален, sw-fallback всегда работает при наличии ffmpeg;
- для R4-MVP полный wgpu-engine не нужен; ASS-export — fallback до завершения E3.

## 7. Статус (2026-12-02)

| Фаза | Статус |
|---|---|
| **E0** (contracts) | 🟡 **в работе у DEVIN** |
| E1 (headless export) | ⚪ planned (ждёт E0) |
| E2 (cursor+zoom) | ⚪ planned (после E1; ∥ E3) |
| E3 (GPU annotations/captions) | ⚪ planned (после E1; вводит wgpu+glyphon → licenses) |
| E4 (live preview) | ⚪ planned (строго после E3) |
| E5 (presets/polish) | ⚪ planned (частично с E1) |

**Блокеров от recorder-core нет:** R1–R4 контракты стабильны и задеплоены (flip `0bc0ec2`).
Единственная внешняя зависимость для E3+ — принять GPU-стек (wgpu/glyphon) → build-size
и лицензии (regen).
