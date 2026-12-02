# NexusVL 0.6.0 — Roadmap (что в `master` после тега 0.5.0; готовность к тегу)

Status: **ready-for-tag** (обновлено 2026-12-02 W-DOCS-RELEASE-FINAL; ранее
W-DOCS-STATUS-SYNC / W-ROADMAP-060-STATUS / W-060-FEATURE-AUDIT / W-060-CHECKLIST-3).
Базис: тег `v0.5.0` = `8191fff`. Всё ниже — коммиты, которые ушли в `master`
**после** тега (**98+ коммитов** на `origin/master`, `git rev-list --count v0.5.0..origin/master`),
т.е. это багаж для 0.6.0, а не то, что вошло в 0.5.0.

> **Статус (W-DOCS-RELEASE-FINAL):** editor-эпик **COMPLETE** (E0–E5 + E4 engine +
> E4D desktop, принято CODEX+ARCH). **Editor-страница `#/editor` смонтирована**
> (`a1fce3a`); **snapshot / AB-loop** (`886205b`) и **split-at-playhead** (`ed8c0bb`)
> в `origin`. CODEX `W-060-FINAL-SWEEP` = **PASS**. **0 hard-блокеров к тегу.**
> Отложено в 0.6.1: E3-B GPU *включённый*, native-preview-surface (за feature OFF),
> LOW/MED ниты. Merge-gate — `docs/RELEASE-CHECKLIST-0.6.0.md` §2.

Тема 0.6.0 (предварительно): **включить то, что уже готово** — flip рекордера,
редактор (E0/E1/E2/E3-A/E3-B-код/E5-core), плеер с правкой, TTS, расшифровка проекта,
авто-trim тишины — плюс подпись/апдейтер из 0.5.0-B/C, если к тому моменту будут
секреты owner'а.

## Уже в `master` после тега 0.5.0 (кандидаты в 0.6.0)

| # | Возможность | Базис (`master`) | Готовность |
|---|---|---|---|
| 1 | **Flip рекордера** — нативный захват **по умолчанию** на Windows (`recorder_enabled = cfg!(windows)`), фича `native-recorder` в дефолте | `0bc0ec2` (+ `7435e0a`) | 🟢 код готов, документирован (README/RECORDER-GUIDE) |
| 2 | **Editor shell** — страница `#/editor/:projectId`, маршрут, превью, кнопка Transcribe; каркас рабочего пространства | `fd99924` + mount `a1fce3a` | 🟢 **в master, СМОНТИРОВАНА** — `Window.tsx` имеет ветку `page === "editor"` → `<Editor/>`, `Record.tsx` — кнопка «Open editor» (`go("editor",{projectId})`); Transcribe/Export/аннотации достижимы |
| 3 | **TTS через Fish Audio** — провайдер `Off/Fish Audio`, `reference_id`, ключ в `secrets.json`, кнопка Test | `3232e87` | 🟢 функционально (единственная точка синтеза — Test); документирован (README/DESIGN §6.2) |
| 4 | **Расшифровка проекта (Transcribe)** — локальный whisper → `captions.json` + `captions.srt` + `transcript` библиотеки; кнопка на editor-странице | `547f454` (W-REC-AI-SUBTITLES) | 🟢 **DONE** — код+кнопка в master, editor-страница смонтирована (`a1fce3a`) → достижимо; документирован (RECORDER-GUIDE §8) |
| 5 | **Плеер с правкой (player page)** — `#/player?asset=ID`: playback/speed/volume/fullscreen, trim in/out→новый ассет, replace audio, audio-only m4a, silence scan→remove, mute+precise, waveform | `6dc6e65..1699b6b`, `105fd45`, `15ab022` | 🟢 **DONE** (UI-трек; `docs/PLAYER-GUIDE.md`): audio-UI (waveform без video) + keyboard shortcuts. **snapshot / AB-loop — 🟢 в HEAD** (`886205b`, backend `library_snapshot`); **split-at-playhead — 🟢 в HEAD** (`ed8c0bb`) |
| 6 | **Авто-обрезка тишины (backend + UI)** — детект тишины + keep-ranges, `library_silence_scan`, `library_waveform`, кнопка **Remove silences** (`task_cut_ranges`) | `3b9dece`, `7a7d8d5`, `74ea44e`, `1699b6b` | 🟢 **backend + UI** (в плеере) |
| 7 | **Annotations UI** — панель аннотаций на editor-странице: список, add/edit (текст, Start/End), save/delete; canvas-рисование | `f689a14`, `731aea4` | 🟢 **DONE** — код в master, editor-страница смонтирована (`a1fce3a`) → достижима; canvas-рисование боксов/текста + sync |
| 8 | **Editor engine E0+E1+E5-core+E2** — crate `nexusvl-editor-engine`: contract/RenderDocument v1, headless ffmpeg export, presets/encoder probe/jobs/metadata/thumbnail, cursor+zoom FX | `ff4b7d9`, `519d38a`, `30d4dd4`, `10f4e6d` | 🟢 в master; E2-ниты CROP/PAD закрыты (`35b7e18`+`bb8b875`); подробно — `docs/ROADMAP-EDITOR.md` §7 |
| 9 | **Editor E3-A** (annotations/captions data path) — loader/layout, SRT/ASS import/normalize/remap, subtitles burn, CLI captions import, N1/N2/F1/D7 | `c5f7329` (+ review-fixes `35b7e18`) | 🟢 в master (ACCEPT WITH NITS, scope E3-A) |
| 10 | **Editor E3-B** (GPU compositor) — `gpu/` (CPU tess + headless wgpu device + glyphon TextStack), `gpu_overlay.rs`, `GpuOverlayCompositor` (HIGH-2 contract, parity=Exact) | `35b7e18`, `480e109` | 🟡 **LANDED, ACCEPT WITH NITS**, но `wgpu`/`glyphon` **OFF by default** → не в релизной сборке. **0.6.0 идёт на ASS-fallback**; включение GPU → 0.6.1 (см. Open questions) |
| 11 | **Editor E5-layout / social** — C3 `layoutTemplate` precedence, камера layout hint, аспекты 9:16/1:1/4:5, safe-margins | `698a544` (W-ED-E5L-IMPL) | 🟢 **LANDED в master** (`export/layout_templates.rs` +1254 стр., e2e +219); UI-видинга в редакторе пока нет (engine-only) |
| 12 | **Editor E4 (live preview) + E4D desktop** | engine `6c41b17..72f10a1`, desktop `21cbab4`/`e79a0ff`/`0b42d37`/`fee4716` | 🟢 **DONE, ACCEPT** — engine-side parity §13 GREEN; E4D desktop preview panel + `editor_preview_*` команды (CODEX we4dreview PASS + ARCH we4dacc). native preview-surface — за feature `preview` (OFF → bitmap fallback) |

## Остаток по editor-эпику (после 0.6.0-кандидатов)

| Что | Статус |
|---|---|
| **E5-layout/social** | 🟢 в master (`698a544`); UI-видинг аспектов/шаблонов — в редакторе доступен (mount `a1fce3a`), residual-полировка в 0.6.1 (nit E5L-N4) |
| **E4 engine + E4D desktop** | 🟢 **DONE, ACCEPT** (§13 parity GREEN; CODEX we4dreview PASS, ARCH we4dacc) |
| **Editor mount fix (W-ED-MOUNT)** | 🟢 **DONE** (`a1fce3a`: `Window.tsx` `page==="editor"` + `Record.tsx` «Open editor») |
| **ниты §5 (E4D-N2..N10, N3/N4/N6-N9, D3-D6/D8, E5L-N4)** | ⚪ LOW/MED, → **0.6.1**; см. `docs/recorder/EDITOR-IMPLEMENTATION.md` §5 (F1/D7/N1/N2/D1/D2/WPV/E5L-N1..N3/E3B-* закрыты) |
| **E2-CROP / E2-PAD** | 🟢 **FIXED** (`35b7e18` cursor crop-aware; `bb8b875` zoom.paddingPx) |
| **E3-B включение в релиз** | ⚪ **OFF в 0.6.0** (ASS-фallback работает); включение GPU = 0.6.1 |
| **snapshot / AB-loop (player)** | 🟢 **в HEAD** (`886205b`; backend `library_snapshot`), + **split-at-playhead** (`ed8c0bb`) |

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

## Exit criteria (ready-for-tag status)

- ✅ Рекордер default-on Windows, лимитации честно описаны (Windows-only бэкенд).
- ✅ Editor: E0–E5 + E4 engine + E4D desktop **в сборке и приняты**; E3-B GPU **OFF**
  (ASS-fallback работает); editor-страница **смонтирована**; E5-layout в движке.
- ✅ Плеер с правкой (вкл. **snapshot / AB-loop / split**) и панель аннотаций доступны из
  UI и задокументированы (`PLAYER-GUIDE`, `ROADMAP-EDITOR`).
- ✅ TTS и Transcribe доступны из UI и задокументированы.
- ⚪ Если секреты есть: подписанные артефакты + живой `latest.json` (0.5.0 → 0.6.0 E2E) —
  **зависит от owner'а** (см. §«Что переносим из 0.5.0»); без них — unsigned alpha.
- ✅ i18n strict зелёный.

> **До тега осталось (не контент, а процедура):** CI 3 платформы + bump версии
> 0.5.0→0.6.0 (3 манифеста + `Cargo.lock`) + ручной Windows smoke. Подробно —
> `docs/RELEASE-CHECKLIST-0.6.0.md` §3–§4.

## Open questions

- **E3-B (GPU) включать в 0.6.0?** → **НЕТ, в 0.6.1.** Код готов (`480e109`), но `wgpu`/
  `glyphon` **off by default** → не в релизной сборке. 0.6.0 идёт на **ASS-fallback**
  (всё работает). Включение = отдельный шаг (`gen-licenses.py` + активация notices;
  ≈+80 крейтов, см. `docs/Licenses-E3B-ENABLE.md`).
- E5-layout — **уже в master** (`698a544`, engine); UI-видинг аспектов/шаблонов в
  редакторе доступен (mount `a1fce3a`), residual-полировка — nit E5L-N4 (0.6.1).
- Подпись: успеем ли B+C к 0.6.0 или снова unsigned alpha (тогда — 0.6.0-B follow-up)?
  **Решает owner до тега.**
- Player snapshot / A-B loop / split — **уже в HEAD** (`886205b`, `ed8c0bb`), входят в
  0.6.0.

## Следующее

Черновик планирования после 0.6.0: **`docs/ROADMAP-0.6.1.md`** (0.6.1 stabilize/opt-in enablement vs 0.7.0 platform/backend expansion). Включает owner-вопросы (E3-B GPU enable, native preview `preview` feature default, signed `latest.json`/codesign), инженерный backlog (OPEN nits §5, macOS/Linux recorder backends, E4D native surface real-window smoke) и предложенный split 0.6.1/0.7.0.
