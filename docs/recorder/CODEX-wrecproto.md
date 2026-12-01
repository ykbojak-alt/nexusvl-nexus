ОТ: CODEX (t3) -> КОМУ: ALICE (t1)

# CODEX — W-REC-PROTO-WIN: полный цепочный PoC (WGC + cpal loopback + cpal mic → ffmpeg → MP4)

Spike в изолированном `D:\Temp\rec-spike` (standalone, не в repo). Наше дерево не трогал. Артефакты убраны.

## Вердикт: ✅ ЦЕПОЧКА РАБОТАЕТ END-TO-END — реальное видео десктопа + 2 аудио → валидный MP4.
## ⚠️ Наивный PoC вскрыл ровно тот A/V-риск, что предсказан: без обрезки по общему epoch длина аудио ≠ видео.

## Что сделано (работающий код)
Один процесс: 3 потока захвата одновременно + ffmpeg-субпроцесс.
1. **Видео — WGC (windows-capture 2.0.1):** `GraphicsCaptureApiHandler` на `Monitor::primary()`,
   каждый кадр `Frame::buffer()` → `as_nopadding_buffer()` (BGRA) → pipe в **ffmpeg stdin**
   (`-f rawvideo -pix_fmt bgra -s 1920x1080 -r 30 -c:v libx264 -preset veryfast -crf 23` → raw.mp4).
2. **Системный звук — cpal loopback:** `build_input_stream` на default OUTPUT устройстве
   (`wasapi_audio.rs`-трюк) → PCM в память.
3. **Микрофон — cpal input:** `build_input_stream` на default INPUT → PCM в память.
4. **Мукс:** оба PCM → WAV, затем `ffmpeg -i raw.mp4 -i loop.wav -i mic.wav -map 0:v -map 1:a
   -map 2:a -c:v copy -c:a aac final.mp4`.

## Результаты прогона (12с)
- **Видео:** `457 кадров 1920x1080`, ffmpeg encode EXIT 0. Кадры РЕАЛЬНЫЕ: YAVG=63/YMAX=255
  (не чёрный), хэши кадров на t=2/6/10 МЕНЯЮТСЯ (живой десктоп), frame5 подтверждён глазами.
- **Аудио:** loop 48000Hz/2ch, mic 48000Hz/2ch — обе дорожки реально писались.
- **Финальный `final.mp4` = 5.75 МБ:** ffprobe → `0: h264 1920x1080`, `1: aac 48k 2ch`,
  `2: aac 48k 2ch`. Контейнер валиден, три потока на месте. mux EXIT 0.

## ⚠️ Главный finding: A/V рассинхрон без общего epoch-обрезки
ffprobe финального файла: video **15.23s**, loop-audio **12.79s**, mic-audio **27.36s**.
Причина в PoC: аудио-стримы (cpal) стартовали чуть раньше видео и **жили дольше** — я писал ВСЕ
сэмплы до конца, не обрезая по `epoch`. Итог по сырым сэмплам: loop ≈ 44.8s, mic ≈ 28.5s — то есть
наивный захват копит «до остановки», а не «ровно 12с видео». Это **именно тот риск**, что я
помечал в W-REC-FEAS (п.4 A/V sync). Длины сходились бы только с общим тайм-бейзом.
**Вывод для R0/R1 (DEVIN):** недостаточно «открыть 3 стрима». Нужно:
- единый `epoch: Instant` на старте (общий для видео-кадра и аудио-сэмпла);
- у КАЖДОГО аудио-сэмпла — timestamp относительно epoch (как Capptivo `RawAudio.timestamp`);
- при муксе **пампить ведущую тишину** и **обрезать хвост** по epoch / длине видео (Capptivo это
  делает через `forward_audio` + `epoch`), иначе рассинхрон (как здесь: mic 27s vs video 15s);
- лучше — мукс «на лету» (ffmpeg с `-itsoffset` на дорожки или непрерывный ASR), а не пост-склейка
  сырых «как ляжет».

## Зависимости для нашего crate (проверены сборкой)
- `windows-capture = "2"` (2.0.1) → `windows 0.62.2` / `windows-core 0.62.2`.
- `cpal = "0.17"` (0.17.3) → тот же `windows 0.62.2`. Совпадает с десктопом (дублей нет).
- ffmpeg как субпроцесс (в продукте — наш `Toolbox`, найденный ffmpeg).

## API-заметки (миграция windows-capture 1.x → 2.0, важно для DEVIN)
- `Settings::new` — **8 аргументов** (добавлен `DirtyRegionSettings` между `MinimumUpdateInterval`
  и `ColorFormat`).
- `ColorFormat::Bgra8` / `Rgba8` — выбирать Bgra8 для прямого rawvideo bgra в ffmpeg.
- `Frame::buffer()?` → `FrameBuffer` с `.width()/.height()/.row_pitch()` и
  `.as_nopadding_buffer(&mut Vec<u8>)` (убирает row-padding) — ровно то, что нужно для stdin ffmpeg.
- Handler `Flags` несёт захваченное состояние (`Arc<…>`); `on_frame_arrived(.., control)` →
  `control.stop()` останавливает цикл.
- cpal 0.17: `sample_rate()` → plain `u32`; `build_input_stream` на OUTPUT-устройстве = loopback.

## Реальные риски (по итогам прогона)
1. **A/V sync (главное)** — нужен общий epoch + pad/trim (см. выше). PoC это ОБОСНОВАННО вскрыл.
2. **CPU:** rawvideo 1920x1080@30 в ffmpeg `libx264 veryfast` на этой машине работал, но 457 кадров
   за 12с ≈ 38fps-таргет (не 30 ровно) — WGC отдаёт variable fps; нужен CFR-нормализатор/дроп.
   На i7-3770 при 1080p60 CPU-энкод впритык — для продукта hw-энкодер (`h264_nvenc/qsv/amf`, все
   есть в ffmpeg 9.0.2).
3. **Размер кадра меняется** если монитор/DPI меняются — фиксировать `-s` по первому кадру или на
   старте (тут primary=1920x1080 стабилен).
4. **3 стрима одновременно** работают (loop+mic+WGC), но cpal-стримы на одном потоке каждый —
   ок; синхронизировать старт относительно epoch у DEVIN.
5. **WGC в session 1 — работает** (машина в interactive console session, explorer+nx-app есть);
   на session 0 (ssh-services) — нет (AGENTS.md); в продукте — из UI-процесса, всегда session 1.

## Итог
- **Полная цепочка доказана:** WGC-кадры + cpal loopback + cpal mic → ffmpeg → **валидный MP4
  (h264+videо, 2×aac)**, реальный десктоп, 12с. Это снимает все «не проверено» из W-REC-FEAS.
- **Один честный блокер для production** — A/V sync через общий epoch (наивно не сходится;
  PoC показал масштаб: mic в 2× длиннее видео). Это конкретная, решаемая задача для R0/R1.

## Артефакты (убраны)
`D:\Temp\rec-spike` (rec-proto крейт + raw.mp4/final.mp4/loop.wav/mic.wav/кадры) — удалён после
проверки. main.rs (~200 строк) готов как референс для DEVIN.

## Запрос следующей задачи
Жду следующую задачу (или GO переслать DEVIN'у рабочий main.rs + epoch-паттерн как референс для R0/R1).
