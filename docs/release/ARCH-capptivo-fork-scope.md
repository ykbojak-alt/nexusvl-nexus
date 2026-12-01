# ARCH capptivo fork/patch scope — privacy hardening post-0.4.0 (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Анализ по `D:\Temp\capptivo-recon` (`SECHAK-AG/capptivo`, `2ad85b0`, v1.0.4, `com.capptivo.desktop`). Код/репо не изменялись; оценка статическая.

## Goal

Прикинуть минимальный fork/patch capptivo для privacy-hardening после 0.4.0: (a) убрать/заглушить updater plugin + startup check, (b) self-host fonts + почистить CSP font-src/googleapis, (c) configurable whisper model source/offline. Оценить файлы/строки, build own binary vs upstream release, поддержку форка при upstream updates.

## Baseline evidence

- Updater: `src-tauri/src/updater.rs` (401 LOC), регистрируется в `src-tauri/src/lib.rs:94,151`; dep `tauri-plugin-updater = "2"` в `src-tauri/Cargo.toml:137-138`; config `src-tauri/tauri.conf.json` `plugins.updater.pubkey/endpoints`; commands `src-tauri/src/commands/mod.rs:117-121`; tray `src-tauri/src/tray.rs:234`; frontend IPC `src/ipc/bindings.ts:44-57`; toast `src/lib/updateToast.tsx`; selfcheck `src/lib/updateToast.selfcheck.ts`; i18n keys `updater.*` в 10 locale файлах.
- Fonts: внешние preconnect/stylesheet в `area.html`, `editor.html`, `recorder.html`; CSP в `src-tauri/tauri.conf.json` `app.security.csp.style-src` имеет `https://fonts.googleapis.com`, `font-src` имеет `https://fonts.gstatic.com data:`. Fonts: Poppins/Orbitron/Inter.
- Whisper: `src-tauri/src/captions/model.rs` (232 LOC) hardcoded `WHISPER_MODEL_URL`, `MODEL_FILE`, `WHISPER_MODEL_SHA256`, download to `app_data_dir()/whisper`; `src-tauri/src/commands/captions.rs` exposes status/download/delete/generate; `src-tauri/src/captions/generate.rs` требует model exists; UI `src/windows/editor/components/CaptionsPanel.tsx`; bindings `src/ipc/bindings.ts:132-137`.

## A) Убрать/заглушить updater plugin + startup check

### Минимальный patch (рекомендуемый для privacy fork)

| Файл | Изменение | Оценка |
|---|---|---:|
| `src-tauri/Cargo.toml` | Удалить `tauri-plugin-updater = "2"` (и при необходимости lockfile refresh) | ~1-2 LOC |
| `src-tauri/src/lib.rs` | Удалить `mod updater;`, `.plugin(tauri_plugin_updater::Builder::new().build())`, `updater::schedule_startup_check(app)` | ~3 LOC |
| `src-tauri/src/updater.rs` | Удалить файл целиком или заменить no-op stub (предпочтительно удалить) | -401 LOC / delete |
| `src-tauri/src/commands/mod.rs` | Удалить регистрацию updater commands | ~5 LOC |
| `src-tauri/src/tray.rs` | Удалить/скрыть пункт "Check for updates" и вызов `updater::spawn_check` | ~5-15 LOC |
| `src-tauri/tauri.conf.json` | Удалить `plugins.updater` block (pubkey/endpoints) | ~6-10 LOC |
| `src/ipc/bindings.ts` | Удалить updater invoke wrappers/types | ~15-25 LOC |
| `src/lib/updateToast.tsx` | Удалить или no-op; удалить listeners `updater://available/status` | -~220 LOC / delete or stub |
| `src/lib/updateToast.selfcheck.ts` | Удалить/обновить | -~30 LOC |
| `src/styles.css` | Удалить `.updater-indeterminate`/keyframes при удалении toast | ~10 LOC |
| `src/lib/i18n/*.ts` (10 locales) | Удалить `updater.*` keys | ~110 LOC total |
| UI mounts/settings (если есть кнопка check updates) | Убрать вызовы/entry points | ~10-30 LOC |

**Итого:** ~14-16 файлов, грубо **-700/+20 LOC** при чистом удалении, или **~60-120 LOC** при feature-guard stub подходе. Чистое удаление лучше для privacy (меньше мёртвого кода), но даёт больше merge conflicts.

### Альтернатива: feature flag `updater`

- Добавить Cargo feature `updater` (default off в privacy fork), `#[cfg(feature="updater")]` в Rust, условная регистрация команд, frontend build-time flag. 
- Плюс: легче rebase на upstream. Минус: больше условной сложности, нужен discipline в CI. Оценка: ~120-180 LOC touched, 12-15 файлов.

## B) Self-host fonts + почистить CSP font-src/googleapis

### Минимальный patch

| Файл/область | Изменение | Оценка |
|---|---|---:|
| `area.html`, `editor.html`, `recorder.html` | Удалить preconnect/Google Fonts `<link>`; добавить local CSS/font preload при необходимости | ~6-12 LOC removed, +3-9 LOC |
| `src-tauri/tauri.conf.json` | Убрать `https://fonts.googleapis.com` из `style-src`, `https://fonts.gstatic.com` из `font-src` | ~2 LOC |
| `src/assets/fonts/` или `public/fonts/` | Добавить self-hosted WOFF2 для Poppins/Orbitron/Inter (только нужные weights; сейчас видно 400/500/600/700 + Inter 600) | +6-12 binary/font files |
| `src/styles.css` или отдельный `fonts.css` | Добавить `@font-face` с `font-display: swap`, локальные `url(...)` | ~40-80 LOC |
| `src/captions/settings.ts` | Проверить font stacks; оставить system-ui fallback | 0-5 LOC |
| Лицензии/NOTICE | Добавить лицензии шрифтов (OFL/Google Fonts attribution) в `THIRD_PARTY_NOTICES.md`/licenses | ~20-60 LOC/docs |

**Итого:** ~7-10 файлов кода/config + font assets + notices. Кодовый diff небольшой (**~60-120 LOC**), основной объём — бинарные font assets и проверка лицензий.

### Риски/замечания

- Нужен визуальный smoke test всех 3 окон и caption font rendering.
- Нужно взять только реально используемые начертания, иначе bundle раздуется.
- CSP нужно менять аккуратно: не сломать `data:`/local asset loading.

## C) Configurable whisper model source / offline

### Минимальный patch

| Файл | Изменение | Оценка |
|---|---|---:|
| `src-tauri/src/captions/model.rs` | Вынести URL/SHA256/model name в config struct; поддержать: `bundled/local path`, `custom URL`, `disabled download`. Сохранить SHA256 verification для remote/custom. Разрешить pre-seeded local file без download. | ~80-140 LOC |
| `src-tauri/src/commands/captions.rs` | Добавить command для get/set model source config или вернуть source status; валидация input | ~20-40 LOC |
| `src-tauri/src/captions/generate.rs` | Использовать resolved model path/source; понятная ошибка в offline mode | ~10-25 LOC |
| `src-tauri/src/lib.rs` / config store | Persist model source setting (app config/app data). Нужен аккуратный формат и default = current HF+small.bin для совместимости upstream или offline-safe default для privacy fork | ~30-60 LOC |
| `src/ipc/bindings.ts` | Новые commands/types | ~10-20 LOC |
| `src/windows/editor/components/CaptionsPanel.tsx` | UI: показать source, "use local file"/"offline pre-seeded"/"download disabled" state; скрыть download when policy forbids | ~40-90 LOC |
| `src/lib/i18n/*.ts` | Новые строки для model source/offline | ~30-60 LOC total |
| Tests | Обновить/добавить unit tests для source resolution, SHA pin behavior, offline mode | ~40-80 LOC |

**Итого:** ~8-12 файлов, грубо **~260-500 LOC**. Это самая содержательная из трёх правок.

### Рекомендуемый privacy-fork режим

- Default: `offline`/`local-only`.
- Разрешить явный local model path или pre-seeded `app_data_dir()/whisper/ggml-small.bin`.
- Remote download выключен по умолчанию; если включается, URL allowlist или явный user-provided URL + SHA256 required.

## Combined scope

| Задача | Файлы | LOC (грубо) | Риск регрессии | Сложность |
|---|---:|---:|---|---|
| A. Updater removal/guard | 14-16 | -700/+20 (delete) или 120-180 (feature flag) | Средний: tray/commands/UI bindings | Низкая/средняя |
| B. Self-host fonts + CSP | 7-10 + assets | 60-120 + font files/notices | Низкий/средний: визуал/CSP | Низкая |
| C. Whisper source/offline config | 8-12 | 260-500 | Средний: captions flow/config migration | Средняя |
| **Всего (минимальный privacy fork)** | **~25-30 уникальных файлов** | **~350-700 чистого кода + assets/docs** | **Средний** | **Средняя** |

## Build own binary vs upstream release

| Вариант | Когда подходит | Плюсы | Минусы |
|---|---|---|---|
| **Использовать upstream release как есть** | Краткосрочный MVP | Нет стоимости сборки/поддержки | Egress остаётся; только внешние mitigations (firewall/hosts/pre-seed) |
| **Собственный бинарь из privacy fork** | Post-0.4.0, если capptivo sidecar идёт в продукт | Реальное отключение egress в коде; контролируемый supply chain; можно убрать updater/fonts/HF URL | Нужна своя CI/build/signing/release инфраструктура; ответственность за security updates; нужно поддерживать patchset |
| **Patch upstream binary in-place** | Почти никогда | Быстро "на коленке" | Хрупко, ломает подписи/целостность, плохо для обновлений и аудита. Не рекомендовать |

**Рекомендация:** для реального privacy-hardening — **собственный бинарь из небольшого fork/patchset**. Для 0.4.0 MVP достаточно external mitigations из `ARCH-capptivo-egress.md`; fork делать post-0.4.0, когда станет ясно, что capptivo остаётся в продукте.

## Fork maintenance при upstream updates

### Ожидаемая боль

- **Updater removal**: низкая/средняя. `updater.rs` изолирован, но touches `lib.rs`, `commands/mod.rs`, `tray.rs`, frontend bindings/toast/i18n. Upstream изменения в updater/tray дадут конфликты.
- **Self-host fonts**: низкая. HTML/CSP/font assets обычно стабильны; конфликты возможны при редизайне UI.
- **Whisper configurable/offline**: средняя. `model.rs`/captions UX могут эволюционировать; нужен аккуратный API для settings.
- **Tauri/plugin bumps**: средняя. Updater plugin и tauri major/minor bumps могут менять wiring.
- **Release pipeline**: отдельная нагрузка — свои signatures, updater metadata (или вообще без auto-updater), notarization/signing.

### Стратегия минимальной поддержки

1. **Держать patchset маленьким и изолированным**: 3 тематических commit/patch серии (`privacy/no-updater`, `privacy/self-host-fonts`, `privacy/offline-whisper`).
2. **Предпочесть feature flags/guards** там, где upstream может принять нейтральный рефактор (особенно whisper model source). Updater для privacy fork проще удалить полностью.
3. **Rebase regularly** на upstream tags, не на random main. Фиксировать baseline commit в NexusVL docs.
4. **CI smoke checks в fork:** `cargo check`, frontend build, grep/assert no external egress endpoints in release config/HTML, captions offline test, app launch smoke.
5. **Не форкать release/signing contracts без необходимости:** если NexusVL управляет запуском sidecar, можно вообще убрать app self-update и обновлять sidecar через NexusVL.
6. **Audit on rebase:** при каждом upstream merge проверять новые network endpoints (`rg https?://`), новые plugins, новые model/download paths.

## Recommended decision

- **0.4.0 MVP:** не fork, использовать external egress controls + disclosure/pre-seed (уже зафиксировано).
- **Post-0.4.0, если sidecar остаётся:** сделать минимальный privacy fork/build с приоритетом `A -> B -> C`. Сначала убрать updater полностью (самый чистый privacy win), затем self-host fonts, затем configurable/offline whisper.
- **Если upstream receptive:** попытаться upstream-ить C (configurable/offline model source) как нейтральную фичу; A/B скорее product-policy specific.
