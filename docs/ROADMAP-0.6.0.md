# NexusVL 0.6.0 — Roadmap (черновик; что уже в `master` после тега 0.5.0)

Status: **draft** (собрано 2026-12-02 FORGE, W-DOCS-STATUS-SYNC; статус-синк
W-ROADMAP-060-STATUS 2026-12-02; scope ещё не залочен с owner'ом).
Базис: тег `v0.5.0` = `8191fff`. Всё ниже — коммиты, которые ушли в `master`
**после** тега (**59 коммитов**, `git rev-list --count v0.5.0..HEAD`), т.е. это багаж
для следующего релиза, а не то, что вошло в 0.5.0.

Тема 0.6.0 (предварительно): **включить то, что уже готово** — flip рекордера,
редактор (E0/E1/E2/E3-A/E3-B-код/E5-core), плеер с правкой, TTS, расшифровка проекта,
авто-trim тишины — плюс подпись/апдейтер из 0.5.0-B/C, если к тому моменту будут
секреты owner'а.

## Уже в `master` после тега 0.5.0 (кандидаты в 0.6.0)

| # | Возможность | Базис (`master`) | Готовность |
|---|---|---|---|
| 1 | **Flip рекордера** — нативный захват **по умолчанию** на Windows (`recorder_enabled = cfg!(windows)`), фича `native-recorder` в дефолте | `0bc0ec2` (+ `7435e0a`) | 🟢 код готов, документирован (README/RECORDER-GUIDE) |
| 2 | **Editor shell** — страница `#/editor/:projectId`, маршрут, превью, кнопка Transcribe; каркас рабочего пространства | `fd99924` (+ `547f454`) | 🟢 в master (UI-превью) |
| 3 | **TTS через Fish Audio** — провайдер `Off/Fish Audio`, `reference_id`, ключ в `secrets.json`, кнопка Test | `3232e87` | 🟢 функционально (единственная точка синтеза — Test); документирован (README/DESIGN §6.2) |
| 4 | **Расшифровка проекта (Transcribe)** — локальный whisper → `captions.json` + `captions.srt` + `transcript` библиотеки; кнопка на editor-странице | `547f454` (W-REC-AI-SUBTITLES) | 🟢 в master; документирован (RECORDER-GUIDE §8) |
| 5 | **Плеер с правкой (player page)** — `#/player?asset=ID`: playback/speed/volume/fullscreen, trim in/out→новый ассет, replace audio, audio-only m4a, silence scan→remove, mute+precise, waveform | `6dc6e65..1699b6b`, `105fd45` | 🟢 **DONE** (UI-трек; `docs/PLAYER-GUIDE.md`); клавиатура/audio-UX — мелкий WIP у SPARK |
| 6 | **Авто-обрезка тишины (backend + UI)** — детект тишины + keep-ranges, `library_silence_scan`, `library_waveform`, кнопка **Remove silences** (`task_cut_ranges`) | `3b9dece`, `7a7d8d5`, `74ea44e`, `1699b6b` | 🟢 **backend + UI** (в плеере) |
| 7 | **Annotations UI** — панель аннотаций на editor-странице: список, add/edit (текст, Start/End), save/delete; canvas-рисование | `f689a14`, `731aea4` | 🟢 **DONE** (UI-трек) |
| 8 | **Editor engine E0+E1+E5-core+E2** — crate `nexusvl-editor-engine`: contract/RenderDocument v1, headless ffmpeg export, presets/encoder probe/jobs/metadata/thumbnail, cursor+zoom FX | `ff4b7d9`, `519d38a`, `30d4dd4`, `10f4e6d` | 🟢 в master; E2-ниты CROP/PAD закрыты (`35b7e18`+`bb8b875`); подробно — `docs/ROADMAP-EDITOR.md` §7 |
| 9 | **Editor E3-A** (annotations/captions data path) — loader/layout, SRT/ASS import/normalize/remap, subtitles burn, CLI captions import, N1/N2/F1/D7 | `c5f7329` (+ review-fixes `35b7e18`) | 🟢 в master (ACCEPT WITH NITS, scope E3-A) |
| 10 | **Editor E3-B** (GPU compositor) — `gpu/` (CPU tess + headless wgpu device + glyphon TextStack), `gpu_overlay.rs`, `GpuOverlayCompositor` (HIGH-2 contract, parity=Exact) | `35b7e18`, `480e109` | 🟡 **LANDED**, но `wgpu`/`glyphon` **OFF by default** → не в релизной сборке; 146 lib + 13 e2e на реальном адаптере. Включать в 0.6.0 или нет — решение owner'а (см. Open questions) |
| 11 | **Editor E5-layout / social** — C3 `layoutTemplate` precedence, камера layout hint, аспекты 9:16/1:1/4:5, safe-margins | — | 🟡 **в работе у DEVIN** (не в master) |
| 12 | **Editor E4 (live preview)** | — | ⚪ следующая после E5-layout (planned) |

## Остаток по editor-эпику (после 0.6.0-кандидатов)

| Что | Статус |
|---|---|
| **E5-layout/social** | 🟡 в работе (DEVIN) |
| **E4 live preview** | ⚪ следующая; ждёт E3-композитор + E5-layout |
| **ниты E5-core (D1–D8)** | ⚪ открыты (кроме F1/D7/N1/N2 — закрыты в `c5f7329`); см. `docs/recorder/EDITOR-IMPLEMENTATION.md` §5 |
| **E2-CROP / E2-PAD** | 🟢 **FIXED** (`35b7e18` cursor crop-aware; `bb8b875` zoom.paddingPx) |
| **E3-B включение в релиз** | ⚪ решение owner'а (фича off; иначе — ASS-fallback, всё работает) |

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
- E5-layout (у DEVIN) — успеет к 0.6.0 или уедет в 0.6.x?
- Подпись: успеем ли B+C к 0.6.0 или снова unsigned alpha (тогда — 0.6.0-B follow-up)?
- Player keyboard/audio-UX (мелкий WIP) — довести до 0.6.0 или ship как есть (кнопки есть)?
