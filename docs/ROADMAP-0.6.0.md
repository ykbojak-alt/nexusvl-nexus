# NexusVL 0.6.0 — Roadmap (черновик; что уже в `master` после тега 0.5.0)

Status: **draft** (собрано 2026-12-02 FORGE, W-DOCS-STATUS-SYNC; scope ещё не
залочен с owner'ом).
Базис: тег `v0.5.0` = `8191fff`. Всё ниже — коммиты, которые ушли в `master`
**после** тега (32 коммита, `git rev-list --count v0.5.0..HEAD`), т.е. это багаж
для следующего релиза, а не то, что вошло в 0.5.0.

Тема 0.6.0 (предварительно): **включить то, что уже готово** — flip рекордера,
редактор (E0/E1/E2/E5-core), TTS, расшифровка проекта, авто-trim тишины — плюс
подпись/апдейтер из 0.5.0-B/C, если к тому моменту будут секреты owner'а.

## Уже в `master` после тега 0.5.0 (кандидаты в 0.6.0)

| # | Возможность | Базис (`master`) | Готовность |
|---|---|---|---|
| 1 | **Flip рекордера** — нативный захват **по умолчанию** на Windows (`recorder_enabled = cfg!(windows)`), фича `native-recorder` в дефолте | `0bc0ec2` (+ `7435e0a`) | 🟢 код готов, документирован (README/RECORDER-GUIDE) |
| 2 | **Editor shell** — страница `#/editor/:projectId`, маршрут, превью, кнопка Transcribe; каркас рабочего пространства | `fd99924` (+ `547f454`) | 🟢 в master (UI-превью) |
| 3 | **TTS через Fish Audio** — провайдер `Off/Fish Audio`, `reference_id`, ключ в `secrets.json`, кнопка Test | `3232e87` | 🟢 функционально (единственная точка синтеза — Test); документирован (README/DESIGN §6.2) |
| 4 | **Расшифровка проекта (Transcribe)** — локальный whisper → `captions.json` + `captions.srt` + `transcript` библиотеки; кнопка на editor-странице | `547f454` (W-REC-AI-SUBTITLES) | 🟢 в master; документирован (RECORDER-GUIDE §8) |
| 5 | **Auto silence-trim (backend)** — детект тишины + keep-ranges, команда `library_silence_scan` | `3b9dece` + `7a7d8d5` | 🟡 backend готов; **UI не подключён** (команда зарегистрирована, но кнопки в интерфейсе нет) |
| 6 | **Editor engine E0+E1+E5-core+E2** — crate `nexusvl-editor-engine`: contract/RenderDocument v1, headless ffmpeg export, presets/encoder probe/jobs/metadata/thumbnail, cursor+zoom FX | `ff4b7d9`, `519d38a`, `30d4dd4`, `10f4e6d` | 🟢 в master; подробно — `docs/ROADMAP-EDITOR.md` §7 |
| 7 | **Editor E3 (GPU annotations/captions)** — impl-spec готов (`ARCH-wede3implspec.md`), код в работе | spec @`30d4dd4` | 🟡 не в master (эпик-работа) |
| 8 | **Editor E4 (live preview)** | — | ⚪ planned (строго после E3) |
| 9 | **Editor E5 full (layout/social)** | поверх E5-core | ⚪ pending |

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
- Editor: E0/E1/E2/E5-core в сборке, E3 как минимум не ломает ASS-fallback; E4 — по
  готовности.
- TTS и Transcribe доступны из UI и задокументированы.
- Если секреты есть: подписанные артефакты + живой `latest.json` (0.5.0 → 0.6.0 E2E).
- i18n strict зелёный.

## Open questions

- Flatten ли silence-trim UI в 0.6.0 или оставить backend до полного auto-trim UX?
- Включать ли E2 (cursor+zoom) в 0.6.0 «как есть» (headless export FX) или ждать E3/E4
  для визуального паритета?
- Подпись: успеем ли B+C к 0.6.0 или снова unsigned alpha (тогда — 0.6.0-B follow-up)?
