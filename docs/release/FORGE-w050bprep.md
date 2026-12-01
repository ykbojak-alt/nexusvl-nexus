# FORGE — W-050-B-PREP: end-to-end аудит updater-потока для 0.5.0-B (read-only)

ОТ: FORGE (t2) -> КОМУ: ALICE (t1)
Дата: 2026-12-01
Волна: W-050-B-PREP (read-only) — код/CI/репо **не менялись**
HEAD: `cc9e0e6`
Источники: `tauri.conf.json`, `scripts/release-sign-updates.sh`, `sign-update.sh`,
`check-update-sig.py`, `check-update-package.sh`, `build-release.sh`,
`build-release-windows.ps1`, `build-release-linux.sh`, `.github/workflows/{release-macos,release-winlinux}.yml`,
`app_update.rs`, `crates/nexusvl-core/src/updater.rs`, `docs/DESIGN.md §15`,
`docs/release/ARCH-{wupdaterci,wupatersign,wsigning}.md`, `docs/ROADMAP-0.5.0.md`
Живые данные: `gh release view 0.4.0`/`0.3.0`, `curl` на updater-endpoint.

## 0. Главное (одна строка)

**Авто-обновление сейчас мертво для ВСЕХ установленных клиентов:** в релизе 0.4.0
лежит **только `NexusVL_0.4.0_x64-setup.exe`** — ни `latest.json`, ни `.sig`,
ни macOS/Linux-пакетов. Endpoint `releases/latest/download/latest.json` отдаёт
**HTTP 404**. `0.5.0-B` — это «оживить» апдейтер: выпустить все 4 платформенных
ассета **с minisign-подписями** и собрать `latest.json`.

## 1. Текущее состояние (факты)

### 1.1 Конфиг клиента (что вшито в бинарь 0.4.0)

| Параметр | Значение | Источник |
|---|---|---|
| `plugins.updater.pubkey` | minisign pubkey, key id **507C2A9A ED2710DC** (`RWTcECftmip8UCY6…`) | `tauri.conf.json:67` (декодировано) |
| `plugins.updater.endpoints` | `https://github.com/ykbojak-alt/nexusvl-nexus/releases/latest/download/latest.json` | `tauri.conf.json:69` |
| `requireSignedVersion` | **true** (версия внутри подписи = версии в latest.json, иначе не ставить) | `tauri.conf.json:71` |
| `windows.installMode` | `passive` | `tauri.conf.json:73` |
| версия | `0.4.0` (в `Cargo.toml`, `package.json`, `tauri.conf.json`) | 3 файла |
| `createUpdaterArtifacts` | **не задан** (Tauri `.sig` при сборке не генерит; подпись — пост-сборкой) | `tauri.conf.json` bundle |

### 1.2 Клиентский чекер (`app_update.rs`, `tauri-plugin-updater 2.14`)

- Регистрация плагина: `main.rs:568` `.plugin(tauri_plugin_updater::Builder::new().build())`; `app_update::init` — `main.rs:676`.
- **Период проверки**: через 60 с после старта, далее каждые 10 мин смотрит, прошло ли 24 ч (`daily()`). Debug-сборки по умолчанию **не** дёргают прод-endpoint (только `CAPTAE_TEST_UPDATE_DELAY`).
- **Поток**: `up.check()` → если новее: авто-скачивание (при `auto` и `fails<3`) → плагин **сам верифицирует minisign-подпись** при скачивании → кладёт в `<data>/app-update/` + сырой `latest.json` (offline-restore) → установка по выходу или «Restart».
- **Двойная верификация**: `download_update` (плагин) + `install()` явно `up.verify(&bytes)` перед установкой; при несоответствии пакет удаляется (`drop_ready`).
- **Install-типы**: macOS `app`, Windows `nsis`, Linux `appimage`/`deb` (deb — свой pkexec-путь, `deb::install`).
- **Блокировки** (`blocked_*`): dmg/translocated/readonly/no_pkexec/unsupported/**test** (тестовый data-dir + прод-endpoint → апдейт не проверяется). `test`-гейт: если `CAPTAE_HOME` задан и endpoint официальный — не качать.
- **Порог**: 3 подряд фейла на версию → перестаёт авто-качать (ждёт клика).
- `newer()`/`parse_version()`: сравнивает x.y.z по числовым префиксам (`0.5.0` > `0.4.0`), суффиксы-буквы отбрасываются. **⇒ версия апдейтера должна быть строго численно больше 0.4.0.**

### 1.3 Скрипты подписи/релиза

| Скрипт | Что делает | Ключ/пароль |
|---|---|---|
| `sign-update.sh <file> <ver>` | `cargo tauri signer sign -f <key> --app-version <ver>` → `<file>.sig`, затем `check-update-sig.py`. Требует tauri-cli ≥ 2.12 (флаг `--app-version`). | key из `CAPTAE_UPDATER_KEY`/`keys/updater.key`; пароль из `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` или macOS Keychain «NexusVL updater signing key» |
| `check-update-sig.py <pkg> <ver> [conf]` | Чистый-Python Ed25519+minisign: сверяет key id с pubkey, подпись файла (BLAKE2b-512 для `ED`), **trusted comment** (version+file), `requireSignedVersion`-семантику | читает pubkey из `tauri.conf.json` |
| `build-release.sh` | macOS: build `.app` → dmg → **updater `NexusVL_<ver>_aarch64.app.tar.gz`** + `sign-update.sh` (если есть ключ) → `check-update-package.sh`. Без ключа — пропускает updater-артефакт. | `keys/updater.key` |
| `release-sign-updates.sh <tag>` | **Локально на Mac**: требует **draft-release**, скачивает win/deb/AppImage с релиза, сверяет SHA256 с CI-логами (`CAPTAE-SHA256`), подписывает все, генерит `latest.json` (4 ключа), upload + `SHA256SUMS.txt`. Не сработает без draft. | ключ на Mac |

### 1.4 CI-воркфлоу (текущие, БЕЗ подписи апдейтера)

| Workflow | Что делает | Чего НЕТ |
|---|---|---|
| `release-macos.yml` | `macos-15`, **unsigned** dmg (`CAPTAE_SIGN_IDENTITY="-"`), печатает `NEXUSVL-SHA256`, upload dmg | нет нотаризации, нет updater `.app.tar.gz`/`.sig` upload, нет секретов |
| `release-winlinux.yml` | `windows-2022` → NSIS `.exe`; `ubuntu-22.04` → `.deb`+`.AppImage`; печатает `CAPTAE-SHA256`, upload | нет Code signing, нет updater `.sig`, **нет latest.json job**, нет секретов |
| `ci.yml` | `cargo test` core+cli, `tsc`, `i18n check`, `build:popup` | не релизный |

### 1.5 Что реально лежит на GitHub (живая проверка)

| Release | isDraft | Ассеты | latest.json | Endpoint |
|---|---|---|---|---|
| **0.4.0** (Latest) | false | **только** `NexusVL_0.4.0_x64-setup.exe` | **нет** | **HTTP 404** |
| 0.3.0 | false | только `NexusVL_0.3.0_x64-setup.exe` | нет | — |

**Вывод:** ни один клиент (0.3.0/0.4.0, любая ОС) не может обновиться — endpoint
404, нет `.sig`, нет macOS/Linux-ассетов. `release-sign-updates.sh` на 0.4.0-релизе
**отказался бы** (не draft + нет усих трёх win/linux-пакетов + mac-пакета).

## 2. Ключевые факты для 0.5.0-B

1. **B зависит от A полностью.** A = выпустить macOS `aarch64.dmg` + Linux `.deb`+`.AppImage`
   в релиз. У 0.4.0 их **нет**. `latest.json` валиден только при **всех 4** ассетах
   (+`.sig`), иначе `release-sign-updates.sh`/`assert` откажется.
2. **Подпись апдейтера ≠ Code signing.** B требует **minisign `.sig`** (4 шт.) —
   это `sign-update.sh`, отдельно от Authenticode/macOS Developer ID (это item C).
   Но **в релиз кладут тот же артефакт, что подписывают Authenticode** — порядок:
   сначала Code sign exe, потом updater-sign его, потом SHA256 (ARCH-wupdaterci §2).
3. **Ключ — переиспользовать существующий** (`keys/updater.key`, pubkey `507C2A9A…`).
   Новая пара сломает верификацию у всех установленных клиентов навсегда
   (ROADMAP §«Updater key — RESOLVED»).
4. **Политика меняется:** DESIGN §15 / AGENTS.md сейчас «key only on maintainer machine,
   never in CI». Owner решил перенести ключ в **GitHub Environment secrets** (env `release`),
   не в обычные repo-secrets. DESIGN §15 надо обновить (отдельная докс-задача / или вместе с B).
5. **`--app-version` обязателен.** `requireSignedVersion=true` ⇒ версия в trusted-comment
   подписи должна равняться версии в `latest.json`. `sign-update.sh` уже делает это
   (tauri-cli ≥ 2.12).
6. **Совместимость форматов имён** проверена: `NexusVL_<ver>_x64-setup.exe`,
   `NexusVL_<ver>_amd64.deb`, `NexusVL_<ver>_amd64.AppImage`, `NexusVL_<ver>_aarch64.app.tar.gz`
   — совпадают с тем, что печатают/генерят build-скрипты и что ждёт `release-sign-updates.sh`.

## 3. Implementation checklist 0.5.0-B (порядок шагов)

> Основано на ARCH-wupdaterci (proposed diffs) + ROADMAP-0.5.0 «Order: A → B → C → E».
> Ничего не применять без отдельного решения ALICE/owner.

### Фаза 0 — Предусловия (owner/инфра)

- [ ] **0.1** Отобрать у 0.4.0 клиентов версию апдейтера **строго > 0.4.0**
  (0.5.0 численно больше — ок; `0.4.1` тоже > 0.4.0, если C не додеют — см. exit criteria).
- [ ] **0.2** Определиться: **github-hosted vs self-hosted mac runner** (ARCH-wupdaterci §2:
  M1 preinstalled Keychain / M2 ephemeral `.p12`+notary API key).
- [ ] **0.3** Выбрать **Windows OV/EV провайдера** (НЕ Azure Artifact Signing — owner).
  Certum/SignPath и т.п.; завести его секреты. (Для B технически нужен только
  updater `.sig`; Authenticode — item C, но exe в релиз пускать уже подписанным.)
- [ ] **0.4** Создать GitHub **Environment `release`**: required reviewers, restrict
  к тегам `v*`/protected branches, запрет fork-PR. Только этот env даёт секреты.

### Фаза 1 — Секреты (owner action, ключ с Mac)

- [ ] **1.1** Environment `release` → `TAURI_SIGNING_PRIVATE_KEY` = содержимое `keys/updater.key`.
- [ ] **1.2** Environment `release` → `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
- [ ] **1.3** (mac, если M2) `APPLE_CERTIFICATE_P12_BASE64`, `APPLE_CERTIFICATE_PASSWORD`,
  `APPLE_API_KEY_*`, `KEYCHAIN_PASSWORD`; (если M1) `CAPTAE_SIGN_IDENTITY`, `CAPTAE_NOTARY_PROFILE`.
- [ ] **1.4** (Windows) провайдерные секреты OV/EV (напр. `SIGNPATH_*` или Certum token).
- [ ] **1.5** **Smoke соответствия ключа**: подписать временный файл в CI-env и
  прогнать `check-update-sig.py` против `tauri.conf.json` pubkey → PASS. (Гард от
  «подписали не тем ключом».)

### Фаза 2 — macOS (A+B): сборочный workflow

- [ ] **2.1** `release-macos.yml`: `environment: release`; `runs-on` под выбранный runner.
- [ ] **2.2** Шаг «Prepare updater signing key»: записать `TAURI_SIGNING_PRIVATE_KEY`
  в `$RUNNER_TEMP/updater.key` (umask 077), `CAPTAE_UPDATER_KEY=...`, **удалять в `always()`**.
- [ ] **2.3** `build-release.sh` уже: подписывает/нотаризует dmg (при identity+notary),
  собирает `app.tar.gz`, подписывает `sign-update.sh`, проверяет `check-update-package.sh`.
  Передать `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, `CAPTAE_SIGN_IDENTITY`, notary-env.
- [ ] **2.4** Печать `CAPTAE-SHA256` для **updater-артефакта** тоже (сейчас только dmg).
- [ ] **2.5** Upload-artifact + `gh release upload`: **dmg + `app.tar.gz` + `app.tar.gz.sig`**.

### Фаза 3 — Windows/Linux (A+B): сборочный workflow

- [ ] **3.1** `release-winlinux.yml`: `environment: release` в jobs `windows` и `linux`.
- [ ] **3.2** Windows: Code-sign NSIS `.exe` (OV/EV) **до** SHA256/updater-sign/upload.
- [ ] **3.3** Windows/Linux: шаг «Sign updater artifacts» — temp key из секрета,
  `sign-update.sh` для `*.exe`, `*.deb`, `*.AppImage` (по версии из тега/conf), затем
  `check-update-sig.py`; удалить ключ.
- [ ] **3.4** Upload-artifact + release upload: добавить `*.sig` рядом с пакетами.
- [ ] **3.5** Печать `CAPTAE-SHA256` для пакетов (уже есть) — сохранить для provenance.

### Фаза 4 — `latest.json` + SHA256SUMS (новый job `publish-updater-metadata`)

- [ ] **4.1** Job `needs: [windows, linux]`, `environment: release`, `ubuntu-22.04`.
- [ ] **4.2** **Draft-guard**: `gh release view <tag> --json isDraft` = true, иначе fail
  (эквивалент `release-sign-updates.sh`).
- [ ] **4.3** Скачать с draft все 8 файлов (4 пакета + 4 `.sig`), включая mac `app.tar.gz.sig`
  (его должен был залить mac-job; если нет — **громкий fail**, это документированный порядок A→B).
- [ ] **4.4** Валидировать каждый `.sig` через `check-update-sig.py` против pubkey.
- [ ] **4.5** Сгенерить `latest.json` с 4 ключами: `darwin-aarch64-app`,
  `windows-x86_64-nsis`, `linux-x86_64-appimage`, `linux-x86_64-deb`; url+signature для
  каждого; `assert` все 4 непустые.
- [ ] **4.6** Upload `latest.json` **только в draft**.
- [ ] **4.7** Пересобрать `SHA256SUMS.txt` из всех ассетов (кроме себя), upload.

### Фаза 5 — Публикация и E2E smoke

- [ ] **5.1** Ручной smoke на draft-релизе: локальный тестовый server/endpoint,
  клиент 0.4.0 → видит новую версию, скачивает, верифицирует `.sig`, ставится.
  Минимум: **Windows** + одна из macOS/Linux.
- [ ] **5.2** Снять draft → publish (теперь `/releases/latest/download/latest.json` живой).
- [ ] **5.3** **Post-publish**: `curl -sSI …/latest.json` = **200**, JSON валиден,
  установленный 0.4.0 видит обновление (`app_update_check` → `available`).
- [ ] **5.4** Обновить DESIGN §15 + AGENTS.md (политика CI-ключей + guardrails),
  закрыть пункт отчёта «DESIGN §15 policy change».

## 4. Риски (ранжировано)

| # | Риск | Влияние | Мера |
|---|---|---|---|
| R1 | **A не закрыт**: 0.4.0-релиз без mac/linux ассетов. B невозможен без них. | Блокер B | Сначала Фаза 2+3 produce, потом Фаза 4 |
| R2 | **Ротация ключа** (если случайно сгенерят новую пару) | НАВСЕГДА ломает апдейт у установленных клиентов (pubkey вшит в бинарь) | Только **переиспользовать** `507C2A9A…`; smoke-гард §1.5 |
| R3 | **`--app-version` mismatch** (подписали без версии / версия ≠ latest.json) | `requireSignedVersion` отвергнет, клиент не поставит | tauri-cli ≥2.12 (скрипт сам проверяет), `check-update-sig.py` в CI |
| R4 | **Ключ в логах/артефактах** | Утечка приватного ключа = подмена обновлений | env-секреты, temp-файл 600, `rm` в `always()`, не `echo` |
| R5 | **Кросс-workflow гонка**: metadata-job раньше mac-upload | fail или неполный latest.json | `needs`/порядок + громкий fail, или single orchestrator-workflow |
| R6 | **`latest.json` в публичный релиз до smoke** | Все клиенты сразу получат непроверенный апдейт | draft-guard (§4.2), publish вручную |
| R7 | **Windows OV/EV провайдер не выбран** | Нельзя подписать exe (item C), но B (updater `.sig`) от этого не зависит | Для B — можно выпустить `.sig` и на неподписанном exe; C отдельно |
| R8 | **`createUpdaterArtifacts` не включён** | Tauri не генерит `.sig` сам | Не нужно: пост-сборка `sign-update.sh` (ARCH рекомендует именно так) |
| R9 | **mac unsigned (0.4.0)**: транslocation/dmg-гейты | Часть mac-клиентов не обновится автоматически (blocked `translocated`/`dmg`) | Ожидаемо; UI показывает причину + «Go to the download page» |

## 5. Что уже готово к переиспользованию (не писать заново)

- `sign-update.sh`, `check-update-sig.py`, `check-update-package.sh` — рабочие, версионно-корректные.
- `build-release.sh` — уже собирает+подписывает+проверяет mac updater-артефакт при наличии ключа.
- `release-sign-updates.sh` — **референс логики** latest.json (4 ключа, asserts, draft-guard,
  SHA256SUMS), которую переносим в CI-job `publish-updater-metadata`.
- `app_update.rs` — клиентская сторона полностью реализована (проверка/скачивание/установка/
  restore offline/3-fails/deb-pkexec/test-гейт). Менять не нужно.
- ARCH-wupdaterci.md — готовые proposed diffs для обоих workflow + secrets-дизайн.

## 6. Bottom line

- **Авто-апдейт сейчас не работает ни у кого**: 0.4.0-релиз = один Windows-`.exe`,
  endpoint **404**, нет `.sig`/`latest.json`/mac/linux-пакетов.
- **0.5.0-B = оживить цепочку**: A (все 4 платформы в релизе) → minisign `.sig` на каждый
  артефакт → `latest.json` (4 ключа) в **draft** → smoke → publish. Порядок строго A→B.
- **Ключ переиспользовать** (`keys/updater.key`, pubkey `507C2A9A…`), перенести в
  **GitHub Environment `release`** + guardrails; ротация = необратимая поломка.
- **Подпись апдейтера (minisign) ≠ Code signing (Authenticode/Developer ID)** — B не
  требует C, но exe в релиз класть уже подписанным (C рядом).
- Скрипты подписи/проверки и клиентский чекер **готовы**; остаётся CI-обвязка
  (секреты + шаги подписи + `publish-updater-metadata` job), на базе ARCH-wupdaterci.
