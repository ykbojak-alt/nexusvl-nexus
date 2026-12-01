ОТ: SPARK (t6) -> КОМУ: ALICE (t1)

# SPARK-W-REC-UX: UX-спека нативного recorder UI (паритет с Capptivo) в дизайн-системе NexusVL

Только спека + макеты-скриншоты, **без кода** (как в задании). Всё в дизайн-системе проекта
(`docs/design/README.md`, `docs/MOTION.md`, `docs/I18N.md` — прочитаны целиком).

## TL;DR

- Построил эталонный макет **4 состояний** recorder'а в Light Glass и снял 4 скриншота (1440×900):
  `idle`, `area`, `recording`, `annotations` — лежат в `D:\Temp\nexusvl-04-recu\`.
- Дал **карту компонентов**: что в текущем `Record.tsx` уже есть, что переиспользуется как есть,
  что надо **добавить** для паритета с Capptivo: (1) панель параметров захвата, реально собирающая
  `RecordingSpec`; (2) оверлей выбора области; (3) живой превью + камера-PiP; (4) плавающий
  контрол-бар записи; (5) визуальный таймлайн аннотаций вместо «только формы».
- **Главный честный caveat**: макет описывает *нативный* рекордер. Сегодня архитектура —
  sidecar Capptivo (GUI, без CLI) + `launch`/`import`. `RecordingSpec` в протоколе уже есть, но
  **никто его не потребляет** (в `start` уходит `spec: null`). Значит паритет = отдельная задача
  «нативный захват», а этот документ — её UX-контракт.

## 0. Что такое «паритет с Capptivo» (объём)

Запрос: area picker, camera preview, timeline, annotations. Раскладываю на фичи:

| Часть Capptivo | Сегодня в NexusVL | Цель по этой спеке |
|---|---|---|
| Выбор области (area picker) | нет | оверлей выделения → `Rect` → `RecordingSpec.area` |
| Живой превью экрана | нет (только счётчик «Recording…») | превью-сцена в главном окне |
| Камера-PiP | нет | `<video>` PiP в углу превью, `face_cam` |
| Плавающий контрол-бар записи | нет | always-on-top бар: таймер, pause, annotate, stop |
| Параметры захвата (display/audio/fps) | нет (start → `spec: null`) | панель, собирающая `RecordingSpec` |
| Таймлайн аннотаций | нет — только список + форма | дорожки Text/Box над видео + плейхед |
| Аннотации text/box | **есть** (форма + JSON + burn-in) | переиспользовать как есть, добавить визуализацию |

## 1. Конформанс дизайн-системы (что взято и почему)

Макет использует только токены из `docs/design/README.md`:

- **Фон/слои**: `--side #ebebeb`, `--main #f7f7f7`, `--card #fff`, `--well #f3f3f3`. Контент — непрозрачный.
- **Текст**: `--ink #171717`, `--ink2 #525252`, `--ink3 #8b8b8b`, `--ink4 #b4b4b4`; числа — `font-variant-numeric: tabular-nums` (таймер, размеры, байты).
- **Акцент** `--accent #007aff` — **только** на рамке выделения области и на дорожке Text в таймлайне. Основная кнопка = почти-чёрная капсула (`#171717`), **не** синяя.
- **Статусные цвета только на мелких значках**: красная точка записи `--err #d6382a`, зелёный свитч `#34c759` (системный).
- **Glass — только для плавающих оверлеев**: `rgba(255,255,255,.68)` + `backdrop-filter: blur(24px) saturate(1.8)`. Применён к плавающему контрол-бару и к бару выбора области. Никакого glass на контенте.
- **Радиусы**: карточка 14px, floating/menu 16px, input/dialog 20px, мелкие контролы 8/10px — соблюдено.
- **Тени**: `--sh-card` (карточки), `--sh-float` (плавающие), `--sh-dialog` (если понадобится модалка).

Скриншоты-эталоны (открывать в 1440×900):

| Файл | Состояние | Что доказывает |
|---|---|---|
| `D:\Temp\nexusvl-04-recu\recux-idle.png` | Idle | панель параметров захвата + hero + список |
| `D:\Temp\nexusvl-04-recu\recux-area.png` | Area picker | dim-оверлей, рамка 1280×720 с ручками, glass-бар |
| `D:\Temp\nexusvl-04-recu\recux-recording.png` | Recording | превью + камера-PiP + плавающий контрол-бар |
| `D:\Temp\nexusvl-04-recu\recux-annotations.png` | Annotations | видео + таймлайн дорожками + инспектор |

Исходник макета (разметка/CSS в одном файле, без кода продукта): `D:\Temp\nexusvl-04-recu\mock.html`
(`?state=idle|area|recording|annotations`).

## 2. Описания состояний

### 2.1 Idle (готов к записи)

Layout: `Topbar("Record", "Screen recording · Capptivo connected")` → hero-карточка → карточка параметров → «Recent recordings».

- **Hero**: `h2` 24/600 «Record your screen», описание в одну строку, ряд кнопок:
  `● Start recording` (primary-капсула), `Import recording…` (secondary), мета «Ready · Ctrl/Cmd+Shift+R».
- **Capture options** (карточка, строки `.opt` с разделителем `.5px`):
  - **Capture**: сегмент `Full display | Window | Custom area`. Выбор `Custom area` → запускает **Area**-состояние (см. 2.2).
  - **Display**: селект (`.pick`) со списком дисплеев → `RecordingSpec.display`.
  - **Microphone**: свитч → `RecordingSpec.audio`.
  - **Camera**: свитч, сабтайтл «Overlay a camera preview in the corner» → `RecordingSpec.face_cam`.
  - **Frame rate**: сегмент `24 | 30 | 60` → `RecordingSpec.fps`.
- **Recent recordings**: список `.r` — иконка-гантель в `--accentbg`, название, справа `когда · длина · размер` (tabular-nums). Клик → открывает Annotations-состояние.

Переходы: `Start recording` → Recording. `Import recording…` → системный диалог (как сейчас). Клик по записи → Annotations.

### 2.2 Area picker (выбор области)

Отдельное состояние поверх всего окна (в макете — затемняющий слой `rgba(20,22,26,.42)` + «рабочий стол» позади):

- Вне выбранной области — **двойной dim** (`box-shadow: 0 0 0 9999px` на рамке), внутри — чисто.
- **Рамка выделения**: 2px `--accent`, радиус 6px, 8 ручек (белые квадраты с синей обводкой), счётчик `1280 × 720` на чёрной плашке снизу-слева (tabular-nums).
- **Плавающий glass-бар** по центру снизу (blur 24 / saturate 1.8, радиус 16): подсказка «Drag to select an area» · `Cancel` (secondary) · `Use this area` (primary).
- Поведение: тянуть — рисовать/перетаскивать область; ручки — ресайз; `Esc` = Cancel; `Enter` = Use. `Use this area` → `Rect{x,y,w,h}` → возврат в Idle с выбранным `Custom area` и стартом (или в Recording).

Реализационно: нужен отдельный always-on-top прозрачный webview-оверлей над экраном (сейчас такого окна нет). Возвращает `Rect` — ровно тот тип, что уже в `crates/nexusvl-recorder/src/model.rs`.

### 2.3 Recording (идёт запись)

- **Верхняя строка статуса**: красная точка (`--err`, статичная) + таймер `00:03:41` (15/600, tabular-nums) + мета `· 1920×1080 · 30 fps`; справа `Microphone on · Camera on`.
- **Превью-сцена**: тёмная карточка (`#0f1216`, радиус 14) с подписью «Screen · live preview»; в нижнем правом углу — **камера-PiP** 196×110, радиус 12, мягкая тень, подпись «Camera preview».
- **Плавающий контрол-бар** по центру снизу (glass): `● 00:03:41` · разделитель · `❚❚ pause` · `✎ annotate` · `■ stop`. Stop — почти-чёрная капсула с белой иконкой.
- Подсказка: «Floating control bar stays above other windows while you record · Ctrl/Cmd+Shift+R stops».

Поведение: таймер считается от `started_at`; `stop` → импорт в библиотеку (как текущий `recorder_stop`), затем открытие Annotations; `annotate` → переход в Annotations по текущей живой записи; pause — только при нативном рекордере.

### 2.4 Annotations (редактор аннотаций + таймлайн)

Layout: `Topbar("Annotations", "<title> · 1:24")` → сетка `1fr | 340px`:

- **Левая колонка** — видео-кадр (тёмный) с **визуализацией аннотаций**: жёлтая рамка `box` (2px `#FFD400`, заливка 16%) и текстовый лейбл; **внизу — таймлайн** высотой ~150px:
  - линейка времени `0:00 … 1:24` (tabular-nums);
  - **дорожки** `Text` и `Box` (`.tltrack`): клипы по `startMs..endMs` (Text — `--accent`, Box — тёмно-жёлтый), скруглённые;
  - **красный плейхед** (`--err` + мягкое свечение) перетаскивается по времени.
- **Правая колонка — инспектор** (карточка 340px): «New annotation · at 0:39», сегмент `Text | Box`, поле текста / 4 поля позиции, `Starts / Ends`, `Size / Color` (свотч), внизу `Add annotation` (primary) + `Delete` (secondary), и хинт «Export video burns annotations in (ffmpeg drawtext/drawbox)».
- Клик по клипу/плейхеду → подставляет время в форму; клик по аннотации на кадре → выбор (как сейчас `selAnn`).

Это **визуальная надстройка** над уже существующей функциональностью: форма (kind/text/позиция/время/size/color/filled), JSON-хранение и burn-in — **уже реализованы** в `Record.tsx`. Добавляется только рендер кадра, дорожек и плейхеда.

## 3. Карта компонентов `Record.tsx` → что добавить

Текущий файл: `D:\nexus\captae-nexus\apps\desktop\src\pages\Record.tsx` (465 строк). Структура по строкам:

| Строки | Что сейчас | Действие для паритета |
|---|---|---|
| `28` | `export function Record()` | сохранить |
| `30–50` | state: `status, items, busy, sel, anns, selAnn, annBusy, subBusy` + форма (`kind, fText, fStart…fFilled`) | **добавить**: `capture` (full/window/area), `display`, `audio`, `faceCam`, `fps`, `areaRect`, `paused` |
| `54` `refresh` | `recorder_status` + `recorder_list` | без изменений |
| `68–70` | опрос каждые 2000 мс пока `recording` | без изменений (таймер для бара — из `status.started_at`) |
| `88` `launch` | `recorder_launch` | станет осн. действием fallback-режима sidecar |
| `89` `start` | `invoke("recorder_start", { spec: null })` | **ключевой фикс**: собирать реальный `RecordingSpec{display,area,audio,faceCam,fps}` из UI и слать его |
| `92` `stop` | `recorder_stop` → импорт | без изменений; после импорта → Annotations |
| `98–100` `pick` | `recorder_pick` → `recorder_import` | без изменений (Import) |
| `107–211` | annotations: `loadAnns/writeAnns/addAnn/removeAnn/exportAnns/importAnns/exportVideo` | **переиспользовать как есть** |
| `213–241` | subtitles: `transcribe/exportSubtitled` | **переиспользовать как есть** |
| `243–…` | хоткеи: Ctrl/Cmd+Shift+R, Delete | сохранить; при Area добавить `Esc`/`Enter` |
| `271` | `Topbar("Record", "Screen recording with Capptivo")` | развести подзаголовки по состояниям |
| `273–304` | `cp-pane cp-gen-card`: ряд кнопок Open/Start·Stop/Import + статус + `resolved` path | **разбить**: в Idle — hero + кнопки; `resolved` path унести в Settings/вторичную строку |
| `306–338` | список записей `cp-side-row` | переиспользовать (станет «Recent recordings») |
| `340–433` | панель Annotations: заголовок+3 кнопки, список, форма параметров (`Select/TextArea/NumberInput/Switch`) | **добавить таймлайн + превью-кадр**; саму форму оставить в инспекторе |
| `435–458` | панель Subtitles | переиспользовать, встроить вкладкой в инспектор |

### 3.1 Новые компоненты (предлагаемые имена)

1. **`CaptureOptions`** — карточка параметров (сегменты Capture/FPS, Display-селект, свитчи Mic/Camera). Отдаёт `RecordingSpec`.
2. **`AreaPickerOverlay`** — отдельный always-on-top webview: dim + рамка + ручки + glass-бар. Возвращает `Rect`.
3. **`RecordingPreview`** — тёмная сцена + `<video>` живого экрана + `CameraPip` (`<video>` getUserMedia).
4. **`RecordingControlBar`** — плавающий glass-бар (таймер/пауза/аннотация/стоп); в идеале отдельное always-on-top мини-окно.
5. **`AnnotationTimeline`** — линейка + дорожки Text/Box + плейхед; клип = `startMs..endMs`.
6. **`AnnotationStage`** — рендер видео-кадра с наложенными box/text в координатах `x,y,w,h`.

Все — из существующих атомов (`Button`, `Select`, `NumberInput`, `Switch`, `IconButton`, `TextField`) + токенов; новых зависимостей не требуется.

## 4. Backend / протокол (что уже есть)

`crates/nexusvl-recorder/src/model.rs` уже содержит ровно нужное:

- `RecordingSpec { display: Option<String>, area: Option<Rect>, audio: bool, face_cam: bool, fps: u32 }`
- `Rect { x, y, w, h }`
- `RecorderEvent { Started, Progress, Stopped, Failed }`, `RecorderCommand { Start{spec}, Stop }`

Т.е. **панель параметров и area picker ложатся в протокол без изменений Rust-модели**. Чего **нет**:
- бэкенда, который потребляет `Start{spec}` (Capptivo GUI CLI не даёт; `spec` сейчас резерв);
- источника живого превью/камеры (нужен нативный захват: Windows `windows-capture`/`Graphics Capture`, macOS `ScreenCaptureKit`);
- always-on-top окон (area picker, control bar) — их надо добавить в Tauri.

Вывод: UX-спека готова к реализации, но **впереди отдельная инженерная задача «нативный рекордер»**; эта спека — её контракт и не требует менять `RecordingSpec`.

## 5. Motion (`docs/MOTION.md`)

- Hover строк списка — 120ms; press кнопок — 160ms `scale(.97)` `--ease-out-quad`.
- Появление контрол-бара/area-бара — dialog-вход 260ms / выход 150ms; без bounce.
- Новый клип в таймлайне — spring из 8px сверху 0.4s; смена панели (Text↔Box) — spring 0.3s.
- Таймер и плейхед позиция — без анимации (линейно/tabular); красная точка записи — **статичная**.
- `--force-prefers-reduced-motion` (учтено в скриншотах): только fade, без движения/масштаба.

## 6. i18n (`docs/I18N.md`) — новые английские ключи через `t()`

Строки — литералы в английском dict, затем ru. Группами:

- Capture: `"Capture"`, `"Full display"`, `"Window"`, `"Custom area"`, `"Display"`, `"Microphone"`, `"Camera"`, `"Frame rate"`, `"Record system audio and your voice"`, `"Overlay a camera preview in the corner"`.
- Area: `"Drag to select an area"`, `"Use this area"`, `"Cancel"`.
- Recording: `"Recording…"` (есть), `"Camera preview"`, `"Floating control bar stays above other windows while you record"`, `"Pause"`, `"Annotate"`, `"Stop"`.
- Annotations/timeline: `"New annotation"`, `"at {{time}}"`, `"Text"`/`"Rectangle"` (есть), `"Starts"`, `"Ends"`, `"Add annotation"` (есть), `"Delete"`, `"Export video burns annotations in (ffmpeg drawtext/drawbox)"`.
- Hero idle: `"Record your screen"`, `"Capture a display, a window, or a custom area. Annotate afterwards."`, `"Ready"`.

Все — литералами, чтобы экстрактор `scripts/i18n.py` их видел; сначала en, потом ru; типизация — через `i18n/keys.ts`.

## 7. Что в макете новое vs. уже в продукте

- **Новое (макет)**: hero-карточка, панель параметров захвата, area-оверлей, живое превью + PiP, плавающий контрол-бар, визуальный таймлайн + инспектор.
- **Уже в продукте (нужно переиспользовать, не перерисовывать)**: список записей, форма аннотаций (kind/позиция/время/size/color/filled), JSON-импорт/экспорт, burn-in видео, Whisper-субтитры, хоткеи.

## 8. Открытые вопросы к ALICE/владельцу

1. **Объём**: делаем нативный рекордер ради истинного паритета (большая задача: захват+энкод) или макет остаётся целевой картинкой, а пока живёт sidecar-fallback?
2. **Превью**: согласны ли на `getUserMedia` в WebView2 (Windows) для превью/камеры, или сразу нативный кадровый стрим?
3. **Плавающий бар** как отдельное always-on-top окно — ок? (иначе бар живёт только внутри окна приложения).

## Итог

Спека + 4 скриншота готовы. Ужеготовые части `Record.tsx` (аннотации/субтитры/список) переиспользуются; добавляются 6 компонентов, и главный функциональный фикс — **`start` должен слать реальный `RecordingSpec`** вместо `spec: null`. Протокол Rust менять не нужно. Готов, по команде, разложить это в задачи волны (без кода — или с кодом, если дашь добро) и/или снять доп. состояния (window picker, paused).

---
Файл: `D:\nexus\reports\SPARK-wrecux.md`
Копия: `D:\Temp\reports\SPARK-wrecux.md`
Макет: `D:\Temp\nexusvl-04-recu\mock.html`
Скриншоты: `D:\Temp\nexusvl-04-recu\recux-{idle,area,recording,annotations}.png` (1440×900)
