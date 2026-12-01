# ARCH macOS runbook — NexusVL 0.3.0 (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-11-30  
Режим: read-only. Репозиторий не изменялся; сборка не запускалась.

## Scope

Подготовить практический runbook для macOS-релиза NexusVL 0.3.0: что нужно для `.dmg`, подпись/notarization, updater key, какие шаги ручные. Источники: `.github/workflows/release-macos.yml`, `apps/desktop/src-tauri/tauri.conf.json`, `apps/desktop/src-tauri/tauri.release.conf.json`, `scripts/build-release.sh`, `scripts/fetch-sidecars.sh`, `scripts/sign-macos.sh`, `scripts/check-bundle.sh`, `scripts/check-update-package.sh`, `scripts/check-update-sig.py`, `scripts/sign-update.sh`, `scripts/release-sign-updates.sh`, `scripts/render-dmg-background.sh`, `apps/desktop/src-tauri/dmg/*`, `apps/desktop/src-tauri/entitlements/deno.plist`, `docs/DESIGN.md` §15.

## Current state / важные факты

- **Версия:** `apps/desktop/src-tauri/tauri.conf.json` -> `version: 0.3.0`, `identifier: app.nexusvl.desktop`.
- **Updater (base conf):** `plugins.updater.pubkey` задан (minisign public key), `endpoints = ["https://github.com/ykbojak-alt/nexusvl-nexus/releases/latest/download/latest.json"]`, `requireSignedVersion: true`, `windows.installMode: passive`.
- **createUpdaterArtifacts:** в base conf `null` (не задан). `tauri.release.conf.json` тоже не задаёт его. Обновляемый macOS `.app.tar.gz` создаётся вручную скриптом `build-release.sh`, а не Tauri updater artifact.
- **macOS release config:** `apps/desktop/src-tauri/tauri.release.conf.json` задаёт `bundle.macOS.signingIdentity: "-"`, `hardenedRuntime: false`, externalBin/resources (nexusvl, ffmpeg, ffprobe, aria2c, deno, yt-dlp dir, extension, licenses, LICENSE, THIRD_PARTY_NOTICES). Т.е. Tauri build делает ad-hoc/локальную базовую подпись; реальная Developer ID подпись и notarization делаются после сборки `build-release.sh` + `sign-macos.sh`.
- **GitHub workflow `release-macos.yml`:** запускается на `macos-14` (Apple Silicon), только `workflow_dispatch`. Ставит Rust aarch64, Node 22, tauri-cli 2.12.6, делает `npm ci` в `apps/desktop`, запускает `scripts/build-release.sh` с `CAPTAE_SIGN_IDENTITY="-"`. Результат: **unsigned/adhoc DMG без notarization**, SHA256 в summary, artifact upload, опционально attach в Release. Пользователи увидят Gatekeeper предупреждение.
- **Ключи:** `keys/` в `.gitignore` (`.gitignore:4:keys/`), каталога `keys/` в рабочем дереве нет. Updater private key (`keys/updater.key`) не должен попадать в CI/репо.
- **DMG layout:** `apps/desktop/src-tauri/dmg/{settings.py,layout.json,requirements.txt,background.png,background@2x.png}`. `dmgbuild` ставится в `target/dmgbuild-venv` по pinned hashes из `requirements.txt`.

## Что нужно для .dmg

| Область | Требование | Где/как |
|---|---|---|
| Runner/OS | macOS Apple Silicon (`arm64`), для текущего скрипта/sidecars. Workflow: `macos-14`. | `release-macos.yml`, `fetch-sidecars.sh` проверяет Darwin+arm64 |
| Rust | stable + target `aarch64-apple-darwin`, tauri-cli 2.12.6 | workflow / `build-release.sh` ожидания |
| Node | Node 22, `npm ci --no-audit --no-fund` в `apps/desktop` | workflow, `build-release.sh` |
| Python | Python 3.11+ для `dmgbuild` venv | `build-release.sh` (`PYTHON=` можно переопределить) |
| Xcode CLT / codesign / hdiutil / plutil / spctl / stapler / ditto | стандартные macOS инструменты подписи/пакетинга/notarization | `build-release.sh`, `sign-macos.sh`, `check-bundle.sh` |
| Sidecars | ffmpeg/ffprobe, yt-dlp_macos.zip dir, deno, aria2c+libs, nexusvl-cli | `scripts/fetch-sidecars.sh` |
| DMG assets | `dmg/layout.json`, `background*.png`, `settings.py`, pinned `requirements.txt` | `apps/desktop/src-tauri/dmg/` |
| Entitlements | `entitlements/deno.plist` с JIT/unsigned-exec-memory для deno | `apps/desktop/src-tauri/entitlements/deno.plist` |
| Проверки | `check-bundle.sh` после dmg; `check-update-package.sh` если есть updater tgz | `build-release.sh` |

## Ключевые скрипты и роль

- `scripts/build-release.sh` — основной macOS релизный оркестратор: remap путей, notarization credentials, `fetch-sidecars.sh`, `cargo tauri build --config tauri.release.conf.json --bundles app`, re-sign app через `sign-macos.sh`, optional notarize+staple app, собрать DMG через `dmgbuild`, sign/notarize/staple DMG, при наличии `keys/updater.key` собрать updater `.app.tar.gz` и подписать `sign-update.sh`, затем запустить `check-bundle.sh` и `check-update-package.sh`.
- `scripts/fetch-sidecars.sh` — готовит macOS arm64 sidecars в `apps/desktop/src-tauri/binaries/`: ffmpeg/ffprobe (martin-riedl, sha256), yt-dlp dir (official zip + SHA2-256SUMS + gpg sig по `crates/nexusvl-core/assets/yt-dlp-public.key`), deno 2.9.8 (pinned SHA256 + official sha256sum), aria2c из Homebrew + перепаковка dylibs/openssl legacy module, сборка `nexusvl-cli`. Проверяет запуск в sandbox без Homebrew.
- `scripts/sign-macos.sh` — Developer ID подпись внутри `.app`: quarantine cleanup, restore Python.framework layout, sign Mach-O в Resources, sign frameworks, sign MacOS binaries (deno получает entitlements), sign app, verify deep strict, smoke-run hardened runtime без Homebrew.
- `scripts/check-bundle.sh` — read-only проверка DMG: mount, size/plist, sidecars+versions+codesign+no Homebrew refs, signature/notarization/Gatekeeper, frontend embedded assets/no dev/mock/maps, debug hooks/no local paths, extension parity, licenses parity, DMG window/layout/DS_Store, updater pubkey/endpoint/no localhost/version.txt.
- `scripts/check-update-package.sh` — проверка updater `.app.tar.gz`: sig valid for tauri pubkey+version, tar contains only NexusVL.app, no hardlinks/no AppleDouble, extracted app passes codesign/gatekeeper/staple checks, symlink count preserved.
- `scripts/check-update-sig.py` — локальная проверка minisign/Tauri updater signature без внешнего minisign CLI (Ed25519+BLAKE2b).
- `scripts/sign-update.sh` — подписывает updater artifact приватным ключом `keys/updater.key`; пароль берёт из Keychain service `NexusVL updater signing key`, account `nexusvl`, или `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Требует tauri-cli с `--app-version`.
- `scripts/release-sign-updates.sh` — maintainer post-release шаг: берёт локальный macOS updater, скачивает Win/Linux пакеты из draft Release, сверяет SHA256 с логами `release-winlinux.yml`, подписывает Win/Linux update artifacts, генерирует `latest.json` для 4 платформ, опционально upload и пересборка `SHA256SUMS.txt`.
- `scripts/render-dmg-background.sh` — перегенерация DMG background через headless Chrome из `apps/desktop/dist-dmg`; ручной pre-release asset step при изменении DMG дизайна.

## Пошаговый runbook

### A. Решение о типе macOS релиза

1. **CI/быстрый unsigned DMG (текущий workflow):** `Actions -> Release (macOS) -> Run workflow`. Получится DMG artifact/asset, но **не подписан Developer ID, не нотаризован**. Подходит для внутренней проверки, не для "чистого" пользовательского first-run.
2. **Подписанный + нотаризованный DMG:** нужен macOS maintainer runner/машина с Developer ID Application cert в keychain, notarization credentials (App Store Connect API key или notarytool keychain profile), и при необходимости updater private key. Это **вне текущего hosted workflow**.

### B. Подготовка maintainer macOS машины (ручная, один раз)

1. Установить Xcode Command Line Tools, Rust stable (`aarch64-apple-darwin`), Node 22+, Python 3.11+, Git, `gh` auth.
2. Установить tauri-cli 2.12.6: `cargo install tauri-cli --version 2.12.6 --locked`.
3. Убедиться, что Homebrew есть для `fetch-sidecars.sh` (aria2c берётся из Homebrew и перепаковывается). Для воспроизводимого aria2 нужен контролируемый Homebrew env.
4. Импортировать **Developer ID Application** cert + private key в login keychain (codesign identity). Проверка: `security find-identity -v -p codesigning`.
5. Настроить notarization один из способов:
   - **App Store Connect API key**: положить `.p8` в `~/.appstoreconnect/private_keys/AuthKey_<KEY_ID>.p8` или задать `CAPTAE_NOTARY_KEY`; задать `CAPTAE_NOTARY_KEY_ID` (или имя файла), `CAPTAE_NOTARY_ISSUER`.
   - **notarytool keychain profile**: `xcrun notarytool store-credentials <profile>` и задать `CAPTAE_NOTARY_PROFILE`.
   - Можно положить env в `keys/notary.env` (локально, не коммитить; `keys/` gitignored).
6. Подготовить updater signing key **только если нужен macOS updater artifact / latest.json**: `keys/updater.key` (minisign/Tauri private key), пароль в Keychain service `NexusVL updater signing key`, account `nexusvl`, либо `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Публичный ключ должен соответствовать `tauri.conf.json plugins.updater.pubkey`.
7. Убедиться, что `gh` имеет доступ к draft Release и CI logs.

### C. Preflight перед релизом (ручной)

1. Проверить версию/метаданные: `tauri.conf.json version=0.3.0`, updater pubkey/endpoint, release notes, LICENSE/THIRD_PARTY_NOTICES/licenses.
2. Убедиться, что source blockers закрыты (как после bundle audit): нет локальных путей в shipped notices, extension актуален, popup пересобран при изменениях.
3. Проверить `apps/desktop/src-tauri/dmg/background*.png` и `layout.json`; при изменении дизайна DMG запустить `scripts/render-dmg-background.sh` на macOS с Chrome.
4. При изменении updater flow проверить `docs/DESIGN.md` §15 и `app_update.rs` поведение.
5. Не трогать live NEXUS Deck. Сборку делать в чистой/контролируемой копии.

### D. Сборка DMG на maintainer Mac (основной ручной путь)

Из корня repo на macOS:

```bash
export CAPTAE_SIGN_IDENTITY="Developer ID Application: <Team/Name> (TEAMID)"  # или пусто для авто-поиска
# один из вариантов notarization:
export CAPTAE_NOTARY_ISSUER="..."
export CAPTAE_NOTARY_KEY_ID="..."
export CAPTAE_NOTARY_KEY="$HOME/.appstoreconnect/private_keys/AuthKey_<KEY_ID>.p8"
# или: export CAPTAE_NOTARY_PROFILE="nexusvl-notary"
# updater key optional: keys/updater.key + keychain password

scripts/build-release.sh
```

Что произойдёт:

1. Загрузит `keys/notary.env` если есть.
2. Включит remap-path-prefix для Rust/C/C++ (убирает локальные пути из бинарников; важно для check-bundle).
3. `fetch-sidecars.sh`: скачает/проверит sidecars, соберёт `nexusvl-cli`, smoke-check без Homebrew.
4. `cargo tauri build --config tauri.release.conf.json --bundles app`.
5. Если есть Developer ID: `sign-macos.sh` перподпишет app (hardened runtime, timestamp, deno entitlements, deep verify, smoke-run). Затем zip+notarytool submit --wait+staple app.
6. Создаст DMG через `dmgbuild` (pinned venv) с layout/background из `apps/desktop/src-tauri/dmg/`.
7. Подпишет DMG, notarize+staple DMG.
8. Если есть `keys/updater.key`: создаст `target/release/bundle/updater/NexusVL_0.3.0_aarch64.app.tar.gz`, проверит отсутствие hardlinks/AppleDouble, подпишет `sign-update.sh`.
9. Запустит `check-bundle.sh` и, при наличии updater tgz, `check-update-package.sh`.

Ожидаемые артефакты:

- `target/release/bundle/macos/NexusVL.app`
- `target/release/bundle/dmg/NexusVL_0.3.0_aarch64.dmg`
- `target/release/bundle/updater/NexusVL_0.3.0_aarch64.app.tar.gz` + `.sig` (только если есть updater key)

### E. Hosted GitHub workflow (быстрый, но ограниченный)

Workflow: `.github/workflows/release-macos.yml` (`workflow_dispatch`).

- Входы: `tag` (optional), `upload` (bool).
- Делает: checkout, Rust aarch64, Node 22 npm ci, tauri-cli 2.12.6, `CAPTAE_SIGN_IDENTITY="-" scripts/build-release.sh`, печатает SHA256, upload artifact `nexusvl-macos-dmg`, optional `gh release upload`.
- **Не делает:** Developer ID codesign, notarization, stapling, updater tar.gz signing (нет `keys/updater.key`), `latest.json` generation.
- **Результат:** unsigned/unnotarized DMG; пользователи увидят Gatekeeper warning / "открыть?" / ручное разрешение в Privacy & Security.

Использовать как smoke/build artifact, не как финальный доверенный канал.

### F. Updater / публикация (ручной maintainer flow)

`docs/DESIGN.md` §15: приватный ключ подписи обновлений только на машине мейнтейнера, никогда в CI. `latest.json` проверяется Tauri updater; `requireSignedVersion=true`.

1. Собрать macOS на maintainer Mac с `keys/updater.key` -> получить `NexusVL_0.3.0_aarch64.app.tar.gz` и `.sig`.
2. Собрать/загрузить Windows/Linux assets в **draft Release** (см. `release-winlinux.yml` и `release-sign-updates.sh`).
3. Запустить `scripts/release-sign-updates.sh v0.3.0 [--run <id>] [--no-upload] [--base-url <url>]` на maintainer Mac:
   - проверяет draft release;
   - копирует локальный macOS updater pkg/sig;
   - скачивает Win/Linux пакеты из draft release;
   - сверяет SHA256 с логами CI (`CAPTAE-SHA256` lines);
   - подписывает Win/Linux packages update signatures;
   - генерирует `latest.json` с 4 платформами: `darwin-aarch64-app`, `windows-x86_64-nsis`, `linux-x86_64-appimage`, `linux-x86_64-deb`;
   - загружает updater assets/sigs/latest.json и пересобирает `SHA256SUMS.txt`.
4. Проверить draft release assets и `latest.json` перед публикацией. Публикация draft делает версию видимой для updater.

## Ручные шаги (обязательно)

- Получение/хранение Apple Developer ID Application certificate.
- Настройка notarization credentials (App Store Connect API key или notarytool profile).
- Хранение `keys/updater.key` и пароля в Keychain; **никогда не коммитить**.
- Решение: публиковать только unsigned DMG (CI) или signed+notarized DMG (maintainer).
- Создание draft GitHub Release / выбор тега / публикация после проверки.
- Проверка SHA256 и соответствия CI-артефактов перед подписью updater (`release-sign-updates.sh` это автоматизирует, но запуск ручной).
- При изменении DMG фона — ручной рендер `render-dmg-background.sh` (нужен Chrome/Chromium).
- Smoke test на чистой macOS без Homebrew/без dev tools: установка из DMG, first run, Gatekeeper, auto-update check, yt-dlp/ffmpeg/deno/aria2c sidecars.

## Проверки перед публикацией

- `scripts/check-bundle.sh <dmg>`: PASS все секции 1-9. Особое внимание: секция 3 (Developer ID/hardened runtime/timestamp/staple/Gatekeeper accepted Notarized Developer ID), секция 5 (нет debug hooks/локальных путей), секция 7 (LICENSE/licenses/THIRD_PARTY_NOTICES parity), секция 9 (updater pubkey/endpoint/version.txt).
- `scripts/check-update-package.sh <app.tar.gz> <version>`: PASS, включая Gatekeeper Notarized Developer ID.
- `python3 -I scripts/check-update-sig.py <file> <version> apps/desktop/src-tauri/tauri.conf.json` для каждого update artifact.
- Ручной smoke: скачанный DMG на чистом Mac открывается без "damaged"; app запускается; sidecars работают; Settings -> update channel видит expected endpoint.

## Риски / пробелы

- **Hosted workflow не дает доверенный DMG:** `release-macos.yml` специально unsigned. Для пользовательского релиза нужен maintainer signing/notarization.
- **Updater macOS artifact не создаётся в hosted workflow:** `build-release.sh` пропускает updater tgz без `keys/updater.key`; workflow ключ не имеет и не должен иметь.
- **`tauri.release.conf.json` фиксирует ad-hoc signingIdentity/hardenedRuntime false:** это нормально, потому что build-release.sh переподписывает; но прямой `cargo tauri build --bundles dmg` без скрипта даст не тот signing/notarization flow.
- **Homebrew зависимость `fetch-sidecars.sh`:** aria2c копируется из Homebrew и перепаковывается. Нужна контролируемая arm64 Homebrew среда; иначе воспроизводимость/версия aria2 могут плавать.
- **Нет self-hosted signed runner в workflow:** комментарий в workflow упоминает будущий self-hosted macOS runner с cert + App Store Connect API key, но текущий yaml его не реализует.
- **Отсутствует `keys/` в репо (ожидаемо):** любые шаги с updater signing/notary env требуют ручной локальной настройки секретов.
- **DESIGN.md §15 краткий:** детали фактически закодированы в scripts; при изменении scripts нужно синхронизировать docs.

## Рекомендуемый минимальный go/no-go для 0.3.0 macOS

- Go: signed+notarized DMG, `check-bundle.sh` PASS, updater `.app.tar.gz+.sig` PASS, `latest.json` содержит `darwin-aarch64-app`, smoke on clean Mac.
- No-go: только hosted unsigned DMG, missing notarization/staple, updater key/pubkey mismatch, Gatekeeper reject, check-bundle failures in sections 3/5/7/9.
