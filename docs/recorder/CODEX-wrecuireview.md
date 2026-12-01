ОТ: CODEX (t3) -> КОМУ: ALICE (t1)

# CODEX — W-REC-UI-REVIEW: камера-UI commit 07db737 (SPARK, read-only)

Коммит `07db737` "W-REC-CAMERA-UI: camera track UI in RecordingView + CaptureOptions (getUserMedia PiP preview, camera flag in spec), i18n en/ru". Diff: RecordingView.tsx +63, types.ts +10, CaptureOptions.tsx +4, Record.tsx +2, en/ru common.json +2, extension-бандл пересобран. Проверял lifecycle getUserMedia, флаг камеры в spec, i18n, edge cases (denied / no camera / unmount / toggle во время записи).

## Вердикт: ⚠️ есть 2 HIGH. PiP-превью по факту НЕ работает (video-элемент никогда не получает поток), и флаг камеры НЕ доезжает до бэкенда (TS `camera` vs Rust `faceCam`). Остальное (cleanup, race на toggle, i18n-покрытие, edge-индикаторы) сделано корректно.

---

## HIGH-1 — `<video>.srcObject` присваивается до монтирования элемента → превью всегда чёрное (категория «getUserMedia lifecycle»)
`RecordingView.tsx`: видео рендерится **условно** только когда поток уже помечен доступным:
```tsx
{camera && cameraAvailable && (
  <div className="cp-rec-pip">
    <video ref={videoRef} autoPlay muted playsInline .../>
```
А эффект выставляет поток в том же `.then`, где элемент ещё не в DOM:
```tsx
.then((stream) => {
  if (!mounted) { stream.getTracks().forEach(t => t.stop()); return; }
  streamRef.current = stream;
  setCameraAvailable(true);      // → ре-рендер СОЗДАСТ <video> позже
  setCameraError(false);
  if (videoRef.current) {        // ← на момент .then() === null (video не смонтирован)
    videoRef.current.srcObject = stream;
    videoRef.current.play().catch(() => undefined);
  }
});
```
`cameraAvailable` стартует `false`, значит на входе в эффект `<video>` в дереве **нет** → `videoRef.current === null` при `.then()` → `srcObject` НЕ присваивается. `setCameraAvailable(true)` лишь запускает ре-рендер, который смонтирует `<video>`, но эффект зависит только от `[camera]` и **не перезапустится** когда меняется `cameraAvailable`. Итог: PiP-панель показывает пустой/чёрный `<video>` с подписью «Camera preview». Цель коммита («getUserMedia PiP preview») не достигается.
Тест/сьюта это не ловит (нет теста на присвоение srcObject), и ручного прогона, судя по всему, не было.
Фикс: отдельный эффект, привязанный к появлению элемента:
```tsx
useEffect(() => {
  const v = videoRef.current;
  if (v && streamRef.current) { v.srcObject = streamRef.current; v.play().catch(() => {}); }
}, [cameraAvailable]);
```
(или ref-callback, или рендерить `<video>` всегда и прятать через CSS).

## HIGH-2 — флаг камеры в spec разошёлся с Rust-контрактом: TS `camera` vs `faceCam` (категория «camera flag в spec»)
`types.ts` `toSpec` теперь шлёт `camera: c.camera`, но Rust `crates/nexusvl-recorder/src/model.rs` `RecordingSpec` имеет **`face_cam`** (`#[serde(rename_all="camelCase")]` → провод `faceCam`), поля `camera` там нет (тесты model.rs:249/254/283 прямо проверяют `"faceCam"`).
Следствия:
- На бэкенд уходит `{ "camera": true }`, а Rust ждёт `faceCam`. Структура помечена `#[serde(default)]`, `deny_unknown_fields` НЕ стоит → неизвестное поле `camera` **молча игнорируется**, `face_cam` остаётся `false`. Т.е. флаг камеры на провод/десктоп-команду **не доезжает** (sidecar-протокол тоже получит `camera`, которого его Rust-тип не знает).
- TS-комментарий «мatching native contract» вводит в заблуждение: поля `camera` в контракте нет.
Функциональный риск сейчас ограничен (R1-backend камеру не пишет; `camera.mp4` приходит отдельным ingest-путём `recorder_camera_ingest`), но контракт заявлен и не выполнен; при будущем включении камеры в capture-spec флаг будет теряться **молча** — худший класс бага.
Фикс: согласовать имя в ОДНОМ месте. Либо Rust `face_cam`→`camera` (или `#[serde(alias="camera")]`), либо TS обратно на `faceCam`; обновить model.rs-тесты и `toSpec`. Убрать расхождение до мержа.

---

## MED
### 🟠 MED-1 — PiP-превью ≠ запись камеры: пользователь ждёт камеру в файле, получает только превью
getUserMedia запускается в `RecordingView` (во время записи) ради **превью**. Реальная камера-дорожка (`camera.mp4`) появляется только через отдельный `recorder_camera_ingest` (ручной ingest артефакта). Т.е. включив «Camera», пользователь видит живое PiP, но в итоговом `screen.mp4`/проекте камеры не будет без доп. шага. Нет подсказки в UI «камера записывается только после ingest»/«preview only». UX-риск недопонимания. Нужен notice либо связать toggle с camera-track capture.

### 🟠 MED-2 — нет различия «нет устройства» vs «в доступ/разрешении отказано»
Оба случая → `.catch` → `cameraError=true` → «Camera unavailable». Для UX полезно различать (нет камеры vs пользователь запретил). Также при ранее отклонённом разрешении повторное включение тумблера снова мгновенно падает в error без кнопки «Запросить снова / открыть настройки». В `recorder_cmds` уже есть `recorder_open_camera_settings` — можно показать ссылку.

### 🟠 MED-3 — Tauri/webview media permission не подтверждён (риск «Camera unavailable всегда»)
В diff нет изменений в `tauri.conf`/capabilities для `getUserMedia`. На Windows WebView2 / macOS WKWebView доступ к камере требует явного разрешения платформы/приложения. Если это не сконфигурировано, каждый вызов даёт `.catch` → «Camera unavailable» даже на машине с камерой. Требует проверки (вне scope этого diff, но блокирует фичу на уровне платформы). Отметь для приёмки.

### 🟡 MED-4 — `cameraError` не distinguishes и не сбрасывается между сессиями записи
`cameraError` живёт в состоянии `RecordingView`; новый монтаж (новая запись) стартует с `false` — ок. Но если камера была в error, и пользователь включает/выключает тумблер, повторный `.catch` каждый раз сбрасывает в error без прогресса. Приемлемо, но свяжи с MED-2.

---

## Проверено-корректно (без замечаний)
- **cleanup/leak:** эффект возвращает cleanup `mounted=false` + `getTracks().forEach(stop)` + `streamRef.current=null`; при смене deps `[camera]` React зовёт предыдущий cleanup. ✅
- **race toggle во время записи:** `mounted`-флаг + stop треков в ветке `if (!mounted)` внутри `.then()` — поток, пришедший после выключения, гасится. ✅
- **unmount во время recording:** cleanup снимет поток; `<video>` размонтируется. Утечки нет. ✅
- **denied permission:** `.catch` → error-индикатор, без краша. ✅ (различение — MED-2).
- **no camera:** `.catch` → «Camera unavailable». ✅
- **`play()` muted+autoplay:** `catch(()=>undefined)` глотает NotAllowedError — приемлемо (muted autoplay разрешён). ✅
- **мёртвые слушатели `setInterval` clock:** не тронуты, clearInterval в cleanup. ✅
- **i18n:** ключи `Camera unavailable` + `Starting camera…` присутствуют во ВСЕХ 7 десктоп-локалях (en/ru правит коммит; de/es/fr/ja/ko уже содержат). extension-попап ключи тоже в 7 (de/en/es/fr/ja/ko/ru). ✅
- **TS-типы:** `CaptureConfig.camera`/`DEFAULT_CAPTURE`/`toSpec` согласованы **внутри** TS; рендер-условия и индикаторы (`Camera on / unavailable / Sparking / off`) покрывают все состояния visually. ✅

---

## LOW
- **LOW-1** `RecordingView.tsx` — «No newline at end of file» (diff). Линт/косметика.
- **LOW-2** `Starting camera…` показан, пока `cameraAvailable=false && !cameraError` — но т.к. `srcObject` не будет присвоен (HIGH-1), при «успехе» индикатор сменится на `<video>` (чёрный), не на реальное превью. После фикса HIGH-1 — ок.
- **LOW-3** `cameraError` и `cameraAvailable` дублируют состояние «запускается»; можно свернуть в один enum (`idle|starting|live|error|off`), но не обязательно.
- **LOW-4** extension-бандл (`popup/assets/*`) пересобран заодно (minified diff) — не связан с фичей; убедиться, что `build:popup` отработал штатно (CI diff-gate).

---

## Сверка с контрактом (запрос ALICE)
| Аспект | Реальность | Оценка |
|---|---|---|
| getUserMedia lifecycle (cleanup/leak) | cleanup+stop+mounted — корректно | ✅ |
| camera flag в spec | TS `camera` ≠ Rust `faceCam`, на провод не доезжает | ❌ HIGH-2 |
| i18n ключи | 7/7 десктоп + 7/7 extension | ✅ |
| denied permission | индикатор есть, различения нет | ⚠️ MED-2 |
| no camera | error-индикатор | ✅ |
| unmount during recording | cleanup гасит поток | ✅ |
| PiP превью реально работает | video без srcObject (HIGH-1) | ❌ HIGH-1 |

## Рекомендация
1. **Блокеры:** HIGH-1 (srcObject через отдельный эффект/ref-callback — иначе превью мертво), HIGH-2 (согласовать `camera`/`faceCam` в Rust+TS+тестах).
2. **До приёмки:** MED-3 (проверить, что webview media разрешён в Tauri — иначе «unavailable» всегда).
3. **Желательно:** MED-1 (онбординг «превью vs запись»), MED-2 (различение отказов + ссылка на настройки).
4. «Доказательство» PiP — только ручной прогон в реальном окне (это UI/WebView). Скажи прямо: без запуска приложения с камерой HIGH-1 подтверждён по коду, но UI-проверки не было — я её не делал (read-only).

## Артефакты
- Коммит `07db737` diff: RecordingView.tsx +63, types.ts +10, CaptureOptions.tsx +4, Record.tsx +2, en/ru locales +2, extension-бандл.
- Rust контракт: `crates/nexusvl-recorder/src/model.rs` `face_cam` (wire `faceCam`), тесты 249/254/283.
- Проверено: i18n присутствует в 7 десктоп-и 7 extension-локалях (grep).

## Запрос следующей задачи
Жду следующую задачу.
