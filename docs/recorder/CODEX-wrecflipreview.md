ОТ: CODEX (t3) -> КОМУ: ALICE (t1)

# CODEX — W-REC-FLIP-REVIEW: ревью flip-коммита (recorder_enabled true + default feature), read-only

Ревью **незакоммиченного WIP** на master (`git status`: `M crates/nexusvl-core/src/config.rs`, `M apps/desktop/src-tauri/Cargo.toml`; на диске flip уже применён, `git log -S` его ещё не видит). HEAD = `8191fff` (0.5.0 bump). Diff:
- `config.rs`: `recorder_enabled: false` → `recorder_enabled: cfg!(windows)` (Default).
- `Cargo.toml` [features]: `+ default = ["native-recorder"]`.

## Вердикт: ⚠️ flip технически безопасен (вопросы 1 и 2 — PASS), но вопрос 3 вскрывает продуктовую дыру: на Windows с включённой фичей падение WGC даёт пользователю structured error БЕЗ fallback на sidecar, а сам sidecar на натив-сборке и не нужен/не установлен. Нужно решение по UX падений, не блокер по коду.

---

## (1) `cfg!(windows)` в Default for Settings — сериализация/десериализация существующих settings.json — ✅ БЕЗОПАСНО
- `Settings` помечен `#[serde(default, rename_all = "camelCase")]` (config.rs:128). `#[serde(default)]` на **контейнере** означает: **отсутствующие в JSON поля** берутся из `Default::default()` — включая `recorder_enabled` → `cfg!(windows)`. Т.е. старый `settings.json` БЕЗ ключа `recorderEnabled` на Windows даст `true`, на mac/linux `false`. ✅
- `recorder_enabled: bool` **не** `skip_serializing`/`skip_deserializing` (в отличие от `llm_api_key`/`llm_key_hint` — те пропускаются). Значит:
  - **Существующий usersettings.json С сохранённым `recorderEnabled: false`** (тот, кто когда-то явно выключил) → при десериализации **это значение выигрывает** над Default (serde: present field > default). Это **правильно**: «existing stored values win» — как в комментарии. ✅
  - Если поле есть и `true` — остаётся `true`.
  - Если поля нет — подставится `cfg!(windows)`.
- `load()` (config.rs:261-263): `from_value(v).ok().unwrap_or_default()` — при несовместимости старого файла fallback на Default (с `cfg!`). Никаких паник. ✅
- **Вывод:** миграции не требуется, backend/CLI (`nexusvl` тоже читает config) получат `true` на Windows, `false` на mac/linux. **Один нюанс на будущее:** `cfg!(windows)` зашивается при КОМПИЛЯЦИИ Default; файл settings.json, созданный на Windows (с `recorderEnabled:true`), перенесённый на mac даст `true`, если поле сохранено — но это ожидаемо (явное значение). На чистом mac-профиле без поля — `false`. Консистентно.

## (2) `default = ["native-recorder"]` — не сломает ли mac/linux сборку — ✅ БЕЗОПАСНО (доказано)
Цепочка гейтов проверена:
- `native-recorder = ["nexusvl-recorder/wgc-capture", "nexusvl-recorder/hw-encode"]`.
- В `nexusvl-recorder/Cargo.toml`: `windows-capture`, `cpal`, `windows-sys` — **все** под `[target.'cfg(windows)'.dependencies]` (строки 19-23), optional. `wgc-capture = ["dep:windows-capture","dep:cpal","dep:windows-sys"]`. На не-Windows target эти зависимости **не резолвятся/не компилируются** (cargo target-gating), а `dep:`-элементы не активируются. ✅
- `hw-encode = []` — пустая фича (только разные ffmpeg-аргументы, никаких deps). Платформонезависима. ✅
- Весь `use windows_capture / cpal / windows_sys` — **только** в `backend/windows/{wgc,audio,cursor}.rs`, модуль `pub mod windows` под `#[cfg(all(windows, feature="wgc-capture"))]` (backend/mod.rs:68); `platform_sample` в cursor.rs под `#[cfg(all(windows, feature="wgc-capture"))]` иначе `None` (cursor.rs:179-183). ✅
- `recorder_native::backend_inner()`: `#[cfg(all(feature="native-recorder", windows))]` → WGC; `#[cfg(not(...))]` → `None` (recorder_native.rs:41-50). На mac/linux `backend()` = None → sidecar-fallback путь. ✅
- **Эмпирика CI:** `.github/workflows/release-macos.yml` (macos-15) и `release-winlinux.yml` (ubuntu-22.04) делают полный `cargo tauri build` десктопа — сборка desktop на mac/linux уже в матрице, и она компилирует `nexusvl-desktop` с default-фичами (в релизных конфигах `tauri.release.*.conf.json` нет `default-features=false`). Т.е. если бы target-gating был неполон — mac/linux release падали бы. Локально linux-таргет не поставлен (rustup бинаря нет), поэтому доказательство — статический анализ gating + факт CI-матрицы, не мой локальный кросс-билд. **Остаточный риск:** живой `cargo build` на mac/linux я не гонял — рекомендую CI/у maintainer на mac once перед ship (он всё равно в release-матрице).

## (3) recorder_enabled=true на Windows без sidecar — путь native и падение WGC — ⚠️ ЕСТЬ ДЫРА (UX), не блокер
`recorder_start` (recorder_cmds.rs:191-235):
- `if let Some(backend) = backend()` → на Windows-натив `Some`. Внутри: busy-checks, validate, ffmpeg toolbox, `pipeline.start(&spec,&out_dir).await`.
- **`pipeline.start` Ok** → `*nslot.session = Some` → `Ok(())`. Запись идёт через WGC. Sidecar не нужен. ✅ (путь корректный)
- **`pipeline.start` Err** (WGC не смог стартовать: нет дисплея в сессии, WGC-winrt недоступен, ffmpeg-спавн, 0x0 geometry, и т.п.) → `Err(err) => return Err(classify_start_error(&spec, &err))`. **Немедленный Err, БЕЗ отката на sidecar.** `classify_start_error` мапит в `{permission_denied|busy|internal, message, recovery?, platform?, detail?}`. Пользователь видит структурированную ошибку; **автоматического fallback на Capptivo-сайдкар НЕТ**.
- Fallback на sidecar срабатывает **только** если `backend()` вернул `None` (не-Windows, или фича выключена, или backend не supported). На Windows-натив-сборке `backend()` = `Some` **всегда** → сайдкар-путь **недостижим**, даже если Capptivo установлен и мог бы спасти запись.
- **Почему это осознанно:** native и sidecar не должны записывать одновременно (start_gate/комментарий), а Capptivo на натив-сборке и не требуется. `237d7bc` даже гасит ложное «unavailable» в status для натив-сборок. Т.е. модель «на Windows запись = native, sidecar отсутствует» — намеренная.
- **Риск для пользователя:** если WGC на конкретной машине не стартует (RDP/сессия 0, драйвер, защищённый контент, DRM-окно), пользователь получает ошибку и **не имеет способа записать** через Capptivo-fallback (даже если тот стоит). Это не «сломанный код», а продуктовое решение: либо добавить явный «Try sidecar» recovery-путь для `internal`/unsupported-WGC ошибок, либо принять как ограничение (документировать). **Блокером flip не считаю** (путь recording на Windows работает; падение WGC = редкий edge), но стоит решить: fallback-policy или явное сообщение «native capture failed; sidecar fallback is off on this build».
- **status (237d7bc) корректен:** при натив-бэкенде без sidecar-бинарь status отдаёт `idle` вместо `unavailable` (иначе UI зря звал бы «install Capptivo»). ✅

---

## Итог по трём вопросам
1. **serde/Default — безопасно.** Старые settings.json переживают: отсутствующее поле → `cfg!(windows)`; сохранённое явное значение выигрывает; `load()` fallback на Default без паник. Миграция не нужна.
2. **default-фича на mac/linux — безопасно.** Все windows-deps под `cfg(windows)` + optional; usage только в `cfg(all(windows,feature))`-модулях; backend=None на не-Windows → sidecar путь; CI-матрица исторически собирает desktop на mac/linux (static-proof; живой кросс-билд у меня локально недоступен — низкий остаточный риск).
3. **recorder_enabled=true без sidecar — путь работает, но фолбэка на sidecar нет.** `Some` backend → падение WGC = structured error сразу, sidecar недостижим на натив-сборке. Осознанная модель («на Windows = native only»), но UX падений WGC стоит решить (recovery-«try sidecar» или явное «sidecar fallback off»). Не блокер кода flip.

## Рекомендация
- **Flip по коду — принять (вопросы 1,2 — PASS).** Вопрос 3 — продуктовое решение, не регрессия.
- К flip добавить (желательно): в `classify_start_error` для `internal` на натив-бэкенде — поле `recovery`/`detail` с подсказкой «native capture failed; sidecar fallback is off on native builds — try restarting / different source», чтобы пользователь понимал опции.
- Перед ship — один живой mac/linux `cargo build` десктопа (release-матрица покроет; мой локальный кросс недоступен).

## Артефакты
- Ревью незакоммиченного diff (`M config.rs`, `M Cargo.toml`) на HEAD `8191fff`.
- Факты: `Settings` `#[serde(default)]` (config.rs:128), `load()` fallback Default (:261-263), recorder_enabled не skip (:201); recorder deps `[target.'cfg(windows)']` (Cargo.toml:19-23), `pub mod windows` gate (backend/mod.rs:68), backend_inner cfg (recorder_native.rs:41-50); recorder_start native path `return Err(classify_start_error)` без sidecar-fallback (:222-234); 237d7bc status-unavailable→idle.

## Запрос следующей задачи
Жду следующую задачу.
