# Recorder onboarding copy (user-facing proposals)

Предложения для onboarding / first-run / help-текстов по нативному рекордеру.
По дизайн-докам (`ARCH-wrecr1-4design.md`, `SPARK-wrecux.md`) и фактам из master
(`5f334e9`).

## 1. Feature-анонс (настройки > Запись)

**EN (source):**
> **Screen recording (native)** — Record your screen, a window, or a custom
> area. Capture system audio and your microphone in one recording. Save as
> MP4. Annotations, cursor tracking, and camera overlay included.

**RU:**
> **Запись экрана (нативная)** — Запишите экран, окно или пользовательскую
> область. Системный звук и микрофон в одной записи. Сохраняется как MP4.
> Аннотации, трекинг курсора и оверлей камеры включены.

**DE:**
> **Bildschirmaufnahme (nativ)** — Erfassen Sie Ihren Bildschirm, ein Fenster
> oder einen benutzerdefinierten Bereich. Systemton und Mikrofon in einer
> Aufnahme. Als MP4 gespeichert. Anmerkungen, Cursor-Tracking und
> Kameravorschau enthalten.

**ES:**
> **Grabación de pantalla (nativa)** — Capture su pantalla, una ventana o un
> área personalizada. Audio del sistema y micrófono en una grabación.
> Guardado como MP4. Anotaciones, seguimiento del cursor y overlay de cámara
> incluidos.

**FR:**
> **Enregistrement de l'écran (natif)** — Enregistrez un écran, une fenêtre
> ou une zone personnalisée. Audio du système et micro dans une seule
> enregistrement. Enregistré en MP4. Annotations, suivi du curseur et
> overlay caméra inclus.

**JA:**
> **画面録画（ネイティブ）** — ディスプレイ、ウィンドウ、またはカスタム領域
> をキャプチャ。システム音とマイクを1つの録画に収録。MP4で保存。アノテーション、
> カーソル追跡、カメラオーバーレイ付き。

**KO:**
> **스크린 녹화(네이티브)** — 디스플레이, 창 또는 사용자 지정 영역을 캡처합니다.
> 시스템 오디오와 마이크를 하나의 녹화에 포함합니다. MP4로 저장됩니다.
> 주석, 커서 추적, 카메라 오버레이 포함.

## 2. First-run / onboarding tour (recorder page)

**EN:**
> 1. Pick what to record: a full display, a single window, or a custom area
>    (drag to select).
> 2. Toggle system audio (what you hear) and microphone (your voice).
> 3. Optional: camera overlay in the corner (PiP).
> 4. Press **Record**. A floating bar stays above other windows;
>    **Ctrl/Cmd+Shift+R** stops.
> 5. After stopping: add text or box annotations, then export to MP4
>    (annotations burned in via ffmpeg).

**RU:**
> 1. Выберите, что записывать: весь экран, одно окно или пользовательскую
>    область (перетащите, чтобы выделить).
> 2. Включите системный звук (что вы слышите) и микрофон (ваш голос).
> 3. Необязательно: оверлей камеры в углу (PiP).
> 4. Нажмите **Записать**. Плавающая панель остаётся поверх других окон;
>    **Ctrl/Cmd+Shift+R** — остановка.
> 5. После остановки: добавьте текстовые или прямоугольные аннотации, затем
>    экспортируйте в MP4 (аннотации встраиваются через ffmpeg).

## 3. Recorder bar (floating, during recording)

**EN:**
> **Recording… {time}**
> Screen · System audio · Mic · Camera (if enabled)
> **Stop** (Ctrl/Cmd+Shift+R)

**RU:**
> **Запись… {time}**
> Экран · Системный звук · Микрофон · Камера (если включена)
> **Остановить** (Ctrl/Cmd+Shift+R)

## 4. Recorder unavailable (error state)

**EN:**
> **Recorder unavailable.**
> The native recorder isn't available right now on this system.
> Windows: the recorder is on by default; if it still can't start, your WGC/GPU
> session may be unavailable — try again, or use the sidecar.
> macOS/Linux: the native recorder isn't available yet — use the sidecar.
> Fallback: use the Capptivo sidecar (Settings → Screen recording → "Capptivo binary").

**RU:**
> **Записыватель недоступен.**
> Нативный рекордер сейчас недоступен на этой системе.
> Windows: рекордер включён по умолчанию; если запуск всё равно не удаётся,
> возможно, сессия WGC/GPU недоступна — попробуйте ещё раз или используйте sidecar.
> macOS/Linux: нативный рекордер ещё не доступен — используйте sidecar.
> Fallback: используйте sidecar Capptivo (Параметры → Запись → "Бинарник Capptivo").

## 5. Region picker (overlay, first time)

**EN:**
> **Pick a recording area.**
> Drag to select the region. Esc to cancel.
> The area is cropped from the display (WGC source rect).

**RU:**
> **Выберите область записи.**
> Перетащите, чтобы выделить. Esc — отмена.
> Область вырезается с экрана (WGC source rect).

## 6. Settings → Recording (native recorder section)

**EN:**
> **Native screen recorder**
> - **On by default** (Windows). Turn the recorder off here to stop using it.
> - Backend: `native` (WGC + cpal) | `sidecar` (Capptivo, fallback)
> - Quality: `veryfast` (default, CPU) | `hw` (nvenc/qsv/amf, GPU)
> - Frame rate: 30 / 60
> - Audio: system · microphone · camera (PiP)
> - Save location: [path]
>
> *Windows only. macOS/Linux: sidecar fallback (native not yet available).*

**RU:**
> **Нативный экранный рекордер**
> - **Включён по умолчанию** (Windows). Выключите рекордер здесь, чтобы им не пользоваться.
> - Бэкенд: `native` (WGC + cpal) | `sidecar` (Capptivo, fallback)
> - Качество: `veryfast` (дефолт, CPU) | `hw` (nvenc/qsv/amf, GPU)
> - Частота кадров: 30 / 60
> - Аудио: системный · микрофон · камера (PiP)
> - Место сохранения: [путь]
>
> *Только Windows. macOS/Linux: fallback sidecar (нативный ещё не доступен).*

## 7. Camera overlay (PiP, first time)

**EN:**
> **Camera preview (PiP).**
> Your camera appears in the corner of the recording.
> Toggle off before starting if you don't want it.

**RU:**
> **Предпросмотр камеры (PiP).**
> Ваша камера появляется в углу записи.
> Выключите перед записью, если не хотите её.

## 8. Annotations (after recording)

**EN:**
> **Add annotations.**
> Text, box, or highlight. Drag to position. Double-click to edit.
> Export burns annotations into the MP4 (ffmpeg ASS overlay).

**RU:**
> **Добавьте аннотации.**
> Текст, прямоугольник или подсветка. Перетащите для позиционирования.
> Двойной клик — редактирование. Экспорт встраивает аннотации в MP4
> (ffmpeg ASS overlay).

## Примечания для i18n

- Все copy-строки выше — **source** (EN). Для i18n: добавить в
  `apps/desktop/src/i18n/locales/en/common.json` (source) + `ru/common.json`
  (Russian) + `de/es/fr/ja/ko` (draft, как W-REC-I18N-5).
- Placeholders: `{time}` (recording bar), `{n}` (plural, если появится).
- §-суффиксы: не нужны (все строки уникальные по контексту).
- CLDR-plural: `{n} live stream recordings will stop.` — уже в master (M4+R1),
  но **только `one/other`** для ru (см. `FORGE-wrecplural.md`). Для flip —
  добавить `few`/`many` для ru.
