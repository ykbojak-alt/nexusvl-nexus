# NexusVL 0.6.0 — Roadmap (черновик; что уже в `master` после тега 0.5.0)

Status: **draft** (собрано 2026-12-02 FORGE, W-DOCS-STATUS-SYNC; статус-синк
W-ROADMAP-060-STATUS 2026-12-02; аудит-правка W-060-FEATURE-AUDIT 2026-12-02; scope ещё
не залочен с owner'ом).
Базис: тег `v0.5.0` = `8191fff`. Всё ниже — коммиты, которые ушли в `master`
**после** тега (**67+ коммитов** на `origin/master`, `git rev-list --count v0.5.0..origin/master`;
счёт растёт с каждой волной), т.е. это багаж для следующего релиза, а не то, что вошло
в 0.5.0.

> **Статус после аудита W-060-FEATURE-AUDIT:** подтверждено (код+UI+i18n) — flip, TTS,
> player core, silence/cut, E0/E1/E5-core/E2, E3-A, E3-B (wgpu OFF), annotated export.
> Особое: **E5-layout уже в master** (`698a544`); **Editor-страница `#/editor` — код в
> master, но не смонтирована** (mount fix у SPARK, W-ED-MOUNT, pending); **snapshot/AB-loop —
> WIP** (нет в HEAD).

Тема 0.6.0 (предварительно): **включить то, что уже готово** — flip рекордера,
редактор (E0/E1/E2/E3-A/E3-B-код/E5-core), плеер с правкой, TTS, расшифровка проекта,
авто-trim тишины — плюс подпись/апдейтер из 0.5.0-B/C, если к тому моменту будут
секреты owner'а.

## Уже в `master` после тега 0.5.0 (кандидаты в 0.6.0)

| # | Возможность | Базис (`master`) | Готовность |
|---|---|---|---|
| 1 | **Flip рекордера** — нативный захват **по умолчанию** на Windows (`recorder_enabled = cfg!(windows)`), фича `native-recorder` в дефолте | `0bc0ec2` (+ `7435e0a`) | 🟢 код готов, документирован (README/RECORDER-GUIDE) |
| 2 | **Editor shell** — страница `#/editor/:projectId`, маршрут, превью, кнопка Transcribe; каркас рабочего пространства | `fd99924` (+ `547f454`) | 🟡 **код в master, mount fix pending** — `Editor.tsx` + `route.ts` есть, но `Window.tsx` не имеет ветки `page === "editor"` и `go("editor")` не зовётся ⇒ в рантайме недостижима; SPARK чинит (W-ED-MOUNT) |
| 3 | **TTS через Fish Audio** — провайдер `Off/Fish Audio`, `reference_id`, ключ в `secrets.json`, кнопка Test | `3232e87` | 🟢 функционально (единственная точка синтеза — Test); документирован (README/DESIGN §6.2) |
| 4 | **Расшифровка проекта (Transcribe)** — локальный whisper → `captions.json` + `captions.srt` + `transcript` библиотеки; кнопка на editor-странице | `547f454` (W-REC-AI-SUBTITLES) | 🟡 код+кнопка в master, **но на несмонтированной editor-странице** → в рантайме недостижима до mount fix (W-ED-MOUNT); документирован (RECORDER-GUIDE §8) |
| 5 | **Плеер с правкой (player page)** — `#/player?asset=ID`: playback/speed/volume/fullscreen, trim in/out→новый ассет, replace audio, audio-only m4a, silence scan→remove, mute+precise, waveform | `6dc6e65..1699b6b`, `105fd45`, `15ab022` | 🟢 **DONE** (UI-трек; `docs/PLAYER-GUIDE.md`): включая audio-UI (waveform без video) и keyboard shortcuts. **snapshot / A-B loop — 🟡 WIP** (только рабочая копия `Player.tsx`, на HEAD нет; backend `library_snapshot` отсутствует) |
| 6 | **Авто-обрезка тишины (backend + UI)** — детект тишины + keep-ranges, `library_silence_scan`, `library_waveform`, кнопка **Remove silences** (`task_cut_ranges`) | `3b9dece`, `7a7d8d5`, `74ea44e`, `1699b6b` | 🟢 **backend + UI** (в плеере) |
| 7 | **Annotations UI** — панель аннотаций на editor-странице: список, add/edit (текст, Start/End), save/delete; canvas-рисование | `f689a14`, `731aea4` | 🟡 код в master, **на несмонтированной editor-странице** → недостижима до mount fix (W-ED-MOUNT); in-record flow в `Record.tsx` работает отдельно |
| 8 | **Editor engine E0+E1+E5-core+E2** — crate `nexusvl-editor-engine`: contract/RenderDocument v1, headless ffmpeg export, presets/encoder probe/jobs/metadata/thumbnail, cursor+zoom FX | `ff4b7d9`, `519d38a`, `30d4dd4`, `10f4e6d` | 🟢 в master; E2-ниты CROP/PAD закрыты (`35b7e18`+`bb8b875`); подробно — `docs/ROADMAP-EDITOR.md` §7 |
| 9 | **Editor E3-A** (annotations/captions data path) — loader/layout, SRT/ASS import/normalize/remap, subtitles burn, CLI captions import, N1/N2/F1/D7 | `c5f7329` (+ review-fixes `35b7e18`) | 🟢 в master (ACCEPT WITH NITS, scope E3-A) |
| 10 | **Editor E3-B** (GPU compositor) — `gpu/` (CPU tess + headless wgpu device + glyphon TextStack), `gpu_overlay.rs`, `GpuOverlayCompositor` (HIGH-2 contract, parity=Exact) | `35b7e18`, `480e109` | 🟡 **LANDED**, но `wgpu`/`glyphon` **OFF by default** → не в релизной сборке; 146 lib + 13 e2e на реальном адаптере. Включать в 0.6.0 или нет — решение owner'а (см. Open questions) |
| 11 | **Editor E5-layout / social** — C3 `layoutTemplate` precedence, камера layout hint, аспекты 9:16/1:1/4:5, safe-margins | `698a544` (W-ED-E5L-IMPL) | 🟢 **LANDED в master** (`export/layout_templates.rs` +1254 стр., e2e +219); UI-видинга в редакторе пока нет (engine-only) |
| 12 | **Editor E4 (live preview)** | W-ED-E4-IMPL (локально) | 🟡 **в работе**: A→D (skeleton/cache/degrade/PreviewSession) закоммичено локально, ещё **не** в `origin/master` |

## Остаток по editor-эпику (после 0.6.0-кандидатов)

| Что | Статус |
|---|---|
| **E5-layout/social** | 🟢 **в master** (`698a544`); UI-видинг в редакторе — pending |
| **E4 live preview** | 🟡 в работе (W-ED-E4-IMPL, A→D локально: skeleton/cache/degrade/PreviewSession), ещё не в `origin/master` |
| **Editor mount fix (W-ED-MOUNT)** | 🟡 у SPARK: `Window.tsx` ветка `page==="editor"` + `go("editor")` — пока не закоммичено |
| **ниты E5-core (D1–D8)** | ⚪ открыты (кроме F1/D7/N1/N2 — закрыты в `c5f7329`); см. `docs/recorder/EDITOR-IMPLEMENTATION.md` §5 |
| **E2-CROP / E2-PAD** | 🟢 **FIXED** (`35b7e18` cursor crop-aware; `bb8b875` zoom.paddingPx) |
| **E3-B включение в релиз** | ⚪ решение owner'а (фича off; иначе — ASS-fallback, всё работает) |
| **snapshot / A-B loop (player)** | 🟡 WIP (не в HEAD; backend `library_snapshot` отсутствует) |

## Что переносим из 0.5.0 (блокеры на секретах owner'а)

См. `docs/ROADMAP-0.5.0.md` — эти пункты **не закрылись в 0.5.0** и, если секреты
появятся, переезжают в 0.6.0:

- **B — подписанный `latest.json`** + E2E авто-обновление (нужен updater-ключ в CI
  secrets; **ключ переиспользовать**, не ротировать). Сейчас авто-апдейт мёртв — 0.4.0
  вышел без `latest.json`.
- **C — код-подпись**: macOS Developer ID + нотаризация; Windows Authenticode.
- 0.6.0 планирует выйти **подписанным** (0.5.0 — unsigned alpha).

## Explicitly out of scope (0.6.0)

- Cloud render / upload API (YouTube/TikTok) — не сейчас.
- AI-рефрейминг/субъект-трекинг.
- Capptivo fork/egress-hardening (owner-решение: user-installed sidecar + disclosure).

## Exit criteria (черновые)

- Рекордер default-on Windows, лимитации честно описаны (Windows-only бэкенд).
- Editor: E0/E1/E2/E3-A/E5-core в сборке; E3-B — по решению (фича off; без неё ASS-fallback
  работает); E5-layout/E4 — по готовности.
- Плеер с правкой и панель аннотаций доступны из UI и задокументированы
  (`PLAYER-GUIDE`, `ROADMAP-EDITOR`).
- TTS и Transcribe доступны из UI и задокументированы.
- Если секреты есть: подписанные артефакты + живой `latest.json` (0.5.0 → 0.6.0 E2E).
- i18n strict зелёный.

## Open questions

- **E3-B (GPU) включать в 0.6.0?** Код готов (`480e109`, 146 lib + 13 e2e на реальном
  адаптере), но `wgpu`/`glyphon` **off by default** и в релизную сборку не входят. Включение
  = +≈56 крейтов (build-size/лицензии) → отдельный шаг (`gen-licenses.py` + активация
  notices). Без включения 0.6.0 идёт на ASS-fallback (всё работает).
- E5-layout — **уже в master** (`698a544`, engine); остаётся UI-видинг аспектов/шаблонов в
  редакторе (после mount fix).
- Подпись: успеем ли B+C к 0.6.0 или снова unsigned alpha (тогда — 0.6.0-B follow-up)?
- Player snapshot / A-B loop — довести до 0.6.0 (сейчас WIP, backend `library_snapshot` нет) или ship без них?
