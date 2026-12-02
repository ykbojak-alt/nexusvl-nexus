# NexusVL 0.6.0 — заметки к релизу (черновик)

> **Номер версии — TBD при релизе:** 0.5.1 или 0.6.0 (в тексте ниже — «0.6.0» как
> рабочее имя). Черновик собран по `master` после тега `v0.5.0` (`8191fff`); в 0.5.0
> этих пунктов ещё нет.

> **Неподписанная alpha (если остаётся):** пока код-подпись/`latest.json` не подключены
> к CI (0.5.0-B/C), сборка выходит без подписи — SmartScreen (Windows) / Gatekeeper
> (macOS). Если к релизу секреты owner'а появятся — перепишем этот блок под подписанную
> сборку.

## Новое в 0.6.0 (всё ниже — коммиты в `master` после `v0.5.0`)

### Нативный рекордер теперь включён по умолчанию на Windows (flip)
В 0.5.0 нативный бэкенд был в поставке, но **выключен** (`recorder_enabled = false`).
Flip это переворачивает: на Windows рекордер **включён по умолчанию**, фича
`native-recorder` — в дефолтных features сборки.

- `recorder_enabled = cfg!(windows)` — на Windows `true`, на macOS/Linux остаётся
  `false` (там бэкенда пока нет).
- `default = ["native-recorder"]` — фича теперь собирается по умолчанию.
- Отключить можно per-user в **Settings → Screen recording** (сохранённое значение
  перекрывает дефолт).

### Текст в речь (TTS) через Fish Audio
Озвучивание текста облачным провайдером **Fish Audio** своим ключом (без подписок
NexusVL).

- **Settings → Text-to-speech**: провайдер `Off / Fish Audio`, **Voice ID** (Fish
  `reference_id`, опционально), поле **Key**.
- Ключ хранится в `secrets.json` (доступ только владельцу, права 600), **не** в
  `settings.json`; UI видит только хвост `…последние4`. Кнопка **Clear** стирает.
- **Test** синтезирует короткую фразу и проигрывает её (`tts_test` →
  `api.fish.audio/v1/tts`, Bearer, mp3 128 kbps, normalize). Ошибки — HTTP-статус +
  короткая причина; ключ в логи не попадает.

### Расшифровка записи / AI-субтитры (Transcribe)
Любой записанный проект можно расшифровать локально (тот же faster-whisper; аудио
никуда не уходит).

- Кнопка **Transcribe project** на **странице редактора** проекта
  (`#/editor/:projectId`).
- Пишет рядом с `screen.mp4`: **`captions.json`** (cues, версия 1: язык/модель/
  `created_at`) и **`captions.srt`** (тот же текст в SRT); plain text сохраняется в
  `transcript` связанного элемента Библиотеки → участвует в поиске по субтитрам.
- Пустая речь → понятная ошибка, ничего не пишется; прогон — отслеживаемая задача.

### Каркас редактора (editor shell) + экспорт проекта
- Страница `#/editor/:projectId`: превью видео, таймлайн-сегменты, панель аннотаций,
  переключатель cursor-overlay, кнопка Transcribe.
- **Export project** — экспорт проекта через движок редактора прямо со страницы
  (выбор пресета → headless ffmpeg MP4 + отчёт о результате).

### Движок редактора/экспорта (editor-engine, E0–E2 + E5-core)
Новый crate `nexusvl-editor-engine` — отдельный эпик, не трогает recorder-ядро:

- **E0** — контракт: `RenderDocument` schema v1 + resolver + ADR (граница crate,
  export-truth, artifact-contract).
- **E1** — headless-экспорт: `project.json + screen.mp4 + … → MP4` через ffmpeg;
  trim/cut-сегменты; раскладка камеры; фон/padding; ASS-вжигание аннотаций; атомарный
  export (без частичных файлов).
- **E2** — курсор+зум без wgpu: loader `cursor.json` v1, сглаживание/ресемпл, спрайт
  курсора, click-pulse, zoom-follow/keyframes с deadzone; `cursor_overlay.rs` +
  `zoompan.rs`.
- **E5-core** — presets: каталог пресетов, проба аппаратного энкодера
  (hw → sw fallback), жизненный цикл export-jobs (progress/cancel/retry), metadata +
  thumbnail, C4-отчёт об экспорте.
- **Licenses:** GPU-путь E3 (wgpu/glyphon) ещё **не** подключён как зависимость (см.
  примечание в `licenses/README.md`); для E3+ — regen `licenses/` при добавлении.

### Точная нарезка / multi-range cut (backend)
- `cut_ranges` — вырезание нескольких диапазонов за один проход ffmpeg; команда
  `task_cut_ranges` (multi-range cut → новый ассет). Строки «No ranges to keep» /
  «Cut of {title}» локализованы на 7 языках.

### Авто-обрезка тишины (backend, без UI)
- Детект тишины + вычисление keep-ranges (`core: silence detection + keep-range`),
  команда **`library_silence_scan`** (span'ы тишины + keep-ranges). Готово на уровне
  бэкенда; **UI-кнопки пока нет** — появится в следующих волнах.

### i18n
- UI-строки расширены: редактор (13 ключей ×5 языков), `cut_ranges` (×6 локалей
  Rust-словаря), TTS/transcribe строки. UI — 7 языков (en/ru/de/es/fr/ja/ko).

---

### Изменено
- Рекордер: flip дефолта (Windows) — нативный захват теперь путь по умолчанию.
- Архитектура: `nexusvl-editor-engine` — отдельный crate (E0→E2, E5-core) с
  контрактом RenderDocument и headless-export.

---

### Известные ограничения
1. **Нативный бэкенд захвата — только Windows.** macOS (ScreenCaptureKit) и Linux
   (xdg-desktop-portal) спроектированы, но не поставляются; там `recorder_enabled`
   остаётся `false`.
2. **Подпись/авто-обновление** — если к релизу не подключены (0.5.0-B/C), сборка
   неподписанная, авто-апдейт не живой (нужен подписанный `latest.json`).
3. **Editor:** E3 (GPU annotations/captions через wgpu+glyphon) и E4 (live preview) —
   ещё не в релизе; аннотации на экспорте идут через ASS-fallback. E5 layout/social
   (аспекты 9:16/1:1/4:5) — pending.
4. **Векторные аннотации** (перо/стрелки) не поддерживаются — текст/боксы.
5. **TTS** — единственная точка синтеза сейчас — кнопка **Test** (предпрослушка фразы).
6. **Silence-trim** и **multi-range cut** — бэкенд готов; UI-кнопки — в следующих
   волнах (к моменту релиза может появиться).
7. **Player-trim UI** — в работе (SPARK); если сдаст к релизу — добавим строки сюда.
