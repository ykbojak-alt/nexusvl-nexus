ОТ: CODEX (t3) -> КОМУ: ALICE (t1)

# CODEX — W-REC-AUDIO: WASAPI loopback spike — захват СИСТЕМНОГО звука

Spike в изолированном `D:\Temp\rec-spike` (standalone, вне workspace). Наше дерево не трогал
(в нём сейчас параллельная работа другого агента над recorder — её не касался). Артефакты убраны.

## Вердикт: ✅ РАБОЧИЙ PoC — системный звук захвачен на этой машине (12.01с, peak 0.90, WAV валиден)

## КЛЮЧЕВОЙ ВЫВОД: raw windows-rs WASAPI НЕ нужен — cpal уже умеет loopback

Прочитал эталон Capptivo:
- `system_audio.rs` — это **macOS** (ScreenCaptureKit), к Windows не относится.
- `wasapi_audio.rs` — **вот Windows-путь**, и он делает трюк: `device.build_input_stream(...)` на
  **default OUTPUT device**. cpal сам включает WASAPI loopback, когда на выходном устройстве
  открывают *input*-поток → получаем desktop mix. Никакого отдельного IAudioClient/AUDIODCLIENT
  через windows-rs не нужно.
- Capptivo тоже на **cpal 0.17** (тот же, что мы spike'или в W-REC-FEAS) — т.е. один крейт cpal
  закрывает и микрофон (input device), и системный звук (input-on-output). Windows-rs напрямую не
  требуется.

## PoC — что сделано и доказано
Standalone `rec-audio-spike` (cpal 0.17), 12-секундный захват:
```
output device: "Динамики"
loopback cfg: rate=48000 ch=2 fmt=F32
... peak колеблется 0.02–0.90 (живой звук) ...
captured 1152960 samples = 576480 frames, 2 ch, 48000 Hz => 12.01s
peak=0.9041 rms=0.1058
RESULT: SYSTEM AUDIO CAPTURED (peak=0.9041)
```
- Устройство: **«Динамики»** (default OUTPUT) — берётся именно системный микс, НЕ «Микрофон».
- WAV `system_audio_poc.wav` валиден (ffprobe): **pcm_s16le, 48000 Hz, 2 ch, 12.01s, 2.3 МБ**.
- peak 0.904 / rms 0.106 → это реальный звук, не тишина (не 0) и не шум мика (там был бы другой
  частотный профиль; здесь device = output).

Код PoC (суть): `host.default_output_device()` → `default_output_config()` (f32/48k/2ch shared-mix) →
`device.build_input_stream(&cfg, |data: &[f32]| sink.extend(data), err, None)` → `stream.play()` →
крутим 12с → пишем WAV. Это ровно схема Capptivo `wasapi_audio.rs` (F32-ветка; там ещё I16/U16
fallback).

## Зависимости для нашего crate (версии проверены сборкой)
- **cpal = "0.17"** (собралось 0.17.3). Уже фигурирует у Capptivo и совместим с нашим стеком.
- Транзитивно на Windows: `windows 0.62.2` + `windows-core 0.62.2` (+ windows-collections/future/
  threading/link/result/strings). **Совпадает с десктопом** (`windows-core 0.62` уже есть в
  `apps/desktop/src-tauri`) → второго экземпляра нет.
- Всего 33 транзитивных крейта, все через `windows 0.62.2`.
- Лишних зависимостей (raw `wasapi`/`windows-sys` WASAPI-биндингов) НЕ нужно.

## Замечания / риски (реальные)
1. **Формат shared-mix:** чаще всего F32/48k/стерео; PoC обрабатывает только F32 (as Capptivo
   F32-ветка). В нашем crate надо добавить I16/U16 fallback (у Capptivo они есть в wasapi_audio.rs) —
   иначе на части устройств `build_input_stream` вернёт несобираемый формат. Тривиально.
2. **Exclusive mode / device занят:** loopback работает в shared mode; если эксклюзивно занят —
   stream.play() ошибётся (нужна обработка error_fn). Capptivo тоже полагается на shared.
3. **Нет default output / нет mix:** если звука на устройстве нет — записывается тишина (не ошибка).
   PoC ловит это (peak≈0 → «SILENCE»).
4. **Ресемплинг:** Capptivo НЕ ресемплит — отдаёт native rate/channels в FFmpeg. Нам так же:
   писать в WAV с native rate, не форсить 48k (иначе рассинхрон A/V и качество).
5. **A/V sync:** нужен общий тайм-бейз с кадрами (в PoC `epoch=Instant::now()`; для продукта —
   общий `CaptureHandle::epoch`, как в Capptivo `RawAudio.timestamp`). Это к следующей задаче.
6. **Микрофон отдельно:** loopback = только системный звук; мик — через `build_input_stream` на
   default INPUT device (тот же cpal). Обе дорожки можно писать параллельно двумя стримами, потом
   микшировать/как две дорожки.
7. **`sample_rate`/`channels` типы:** cpal 0.17 → `sample_rate()` = plain u32, `channels()` = u16
   (подтверждено в W-REC-FEAS); в `StreamConfig` те же типы.

## Итог для тебя
- **Системный звук на Windows реализуем одним cpal 0.17** — PoC работает на этой машине (реальный
  микс, валидный 12с WAV). Raw WASAPI через windows-rs НЕ нужен, как и у Capptivo.
- Для продукта: `cpal = "0.17"` в `[target.'cfg(windows)'.dependencies]` (или новый
  recorder-native крейт), F32+I16+U16 ветки, native rate без ресемпла, общий epoch с видео.
- Это снимает самый рискованный пункт из W-REC-FEAS (system-audio loopback «не проверено» → проверено).

## Артефакты (убраны)
`D:\Temp\rec-spike` (PoC крейт + system_audio_poc.wav) — удалён после проверки. Версии:
cpal 0.17.3, windows 0.62.2, windows-core 0.62.2.

## Запрос следующей задачи
Жду следующую задачу (или GO на recorder-native прототип: windows-capture кадры + cpal loopback
+ cpal mic → ffmpeg, с общим epoch).
