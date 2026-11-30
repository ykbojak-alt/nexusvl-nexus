## Новое в 0.4.0

### Запись экрана (Capptivo sidecar) — M1–M4
- **Запись экрана через Capptivo**: интеграция внешнего рекордера Capptivo (v1.0.4, MIT) как sidecar-приложения: «Open Capptivo» → запись → «Import recording» добавляет файл в Библиотеку.
  - `recorder_launch` / `recorder_start` / `recorder_stop` — JSON-lines sidecar-протокол (готов к рекордерам с CLI), `recorder_pick` / `recorder_import` — файловый импорт.
  - **Settings → Screen recording**: включение `recorderEnabled`, путь к бинарю Capptivo, папка автоимпорта, disclosure о сетевой активности Capptivo.
  - **Feature flag**: `recorder_enabled` (по умолчанию **false**) — функционал скрыт до явного включения.

- **Редактор аннотаций**: текст и прямоугольники поверх записи.
  - Хранение `<name>.annotations.json` рядом с видео; экспорт/импорт JSON; хоткеи **Ctrl/Cmd+Shift+R** (запись), **Delete** (удалить аннотацию).
  - **Export video with annotations** — ffmpeg `drawtext`/`drawbox`, результат в Библиотеке как «(annotated)».

- **Субтитры whisper (M3)**: транскрибация записей через встроенный faster-whisper пайплайн.
  - `.srt` + `.vtt` рядом с видео, `assets.transcript` → полнотекстовый поиск.
  - `recorder_export_subtitled` — жжёт субтитры в MP4. Graceful degradation, если whisper не настроен.

- **Библиотека записей (M4)**: записи экрана видны в Library → фильтр **Recordings** (`#/library?kind=recording` deep-link), превью/метаданные, `recorder_import_scan` — автоимпорт новых файлов из настроенной папки при запуске и вручную.

### Архитектура
- Новый crate `crates/nexusvl-recorder` (sidecar-протокол, mock backend для `?mock&rec`).
- `nexusvl-core`: `recorder.rs`, таблица `screen_recordings` в SQLite, `burn_filters()` в ffmpeg.
- 12+ Tauri-команд `recorder_*`, страница `Record.tsx`, пункт Sidebar под флагом.
- i18n: recorder-строки локализованы — Rust-строки на всех 7 языках (en/ru/de/es/fr/ja/ko), UI-строки на en/ru (остальные локали откатываются на английский).

### Лицензии
- Capptivo (MIT) добавлен в `THIRD_PARTY_NOTICES.md` — пользовательская установка, не bundled.

---

### Изменено
- `config.rs`: `recorder_enabled`, `recorder_bin`, `recorder_import_dir`.
- `library.rs`: `screen_recordings` + `library_query kind=recording`, `Asset.isRecording`.
- CI: исправлены 6 падений (i18n plural lookup для En, Windows-only тесты, e2e fixtures) — CI зелёный.

---

### Известные ограничения
1. **Capptivo — GUI-sidecar**: запись руками в Capptivo; JSON-lines протокол ждёт CLI-рекордер. Авто-импорт — по папке (`recorder_import_dir`), не live-watch.
2. **Privacy**: Capptivo — самостоятельное приложение со своими сетевыми обращениями (updater/fonts/whisper-модель); NexusVL не проксирует и disclose'ит это в настройках. Hardening форком — post-0.4.0.
3. **drawtext требует fontconfig/шрифты** в ffmpeg — на экзотических сборках burn может упасть (ошибка видна в Downloads).
4. **Аннотации — per-file JSON**, без БД-индекса/поиска.
5. **Feature flag выключен по умолчанию** — включается в Settings → Screen recording.
6. **Векторные аннотации** (pen/стрелки) не поддерживаются — только text/box.
