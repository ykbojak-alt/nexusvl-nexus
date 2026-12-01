# ARCH updater signing end-to-end — NexusVL releases (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Код/репо не изменялись; анализ по скриптам и конфигу.

## Scope

End-to-end анализ updater-подписи для NexusVL релизов: что нужно для публикации `latest.json` для win/linux/macos (4 платформы), где хранится ключ, что ручное, что можно автоматизировать, что будет если пропустить (0.3.0 пропустили — обновления не будет). Источники: `scripts/release-sign-updates.sh`, `scripts/sign-update.sh`, `scripts/check-update-sig.py`, `scripts/check-update-package.sh`, `scripts/build-release.sh`, `apps/desktop/src-tauri/tauri.conf.json`, `docs/DESIGN.md` §15, `.github/workflows/release-winlinux.yml`.

## Как это устроено (as-is)

### Updater contract в приложении

- `apps/desktop/src-tauri/tauri.conf.json`:
  - `plugins.updater.pubkey` — minisign/Tauri public key (вшит в приложение).
  - `plugins.updater.endpoints = ["https://github.com/ykbojak-alt/nexusvl-nexus/releases/latest/download/latest.json"]`.
  - `plugins.updater.requireSignedVersion = true`.
- Клиент Tauri updater проверяет `latest.json` по endpoint, скачивает указанный artifact и проверяет подпись публичным ключом. Если `latest.json` отсутствует/битый/не содержит нужную платформу/подпись невалидна, обновление не будет установлено.

### 4 платформенных ключа в `latest.json`

`release-sign-updates.sh` генерирует **ровно 4** записи (все обязательны):

| Platform key | Artifact | Источник |
|---|---|---|
| `darwin-aarch64-app` | `NexusVL_<ver>_aarch64.app.tar.gz` (+ `.sig`) | Локальная сборка macOS: `scripts/build-release.sh` создаёт updater tar.gz и подписывает его, если есть `keys/updater.key` |
| `windows-x86_64-nsis` | `NexusVL_<ver>_x64-setup.exe` (+ `.sig`) | CI `release-winlinux.yml` (windows job), asset в draft Release; подпись делает maintainer локально |
| `linux-x86_64-appimage` | `NexusVL_<ver>_amd64.AppImage` (+ `.sig`) | CI `release-winlinux.yml` (linux job), asset в draft Release; подпись делает maintainer локально |
| `linux-x86_64-deb` | `NexusVL_<ver>_amd64.deb` (+ `.sig`) | CI `release-winlinux.yml` (linux job), asset в draft Release; подпись делает maintainer локально |

Скрипт явно валидирует: "четыре ключа... один не может быть пропущен" — иначе Tauri updater ломается для всех платформ.

### Где хранится ключ

| Что | Где | В git/CI |
|---|---|---|
| Private updater key (minisign/Tauri) | `keys/updater.key` (по умолчанию; override `CAPTAE_UPDATER_KEY`) | **Нет**. `keys/` в `.gitignore`. |
| Пароль private key | macOS Keychain, service `NexusVL updater signing key`, account `nexusvl`; либо env `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | **Нет**. Никогда в CI. |
| Public key | `apps/desktop/src-tauri/tauri.conf.json` -> `plugins.updater.pubkey` | Да, публичный, в репо. |
| Notarization credentials (macOS codesign/notary, отдельный контур) | `keys/notary.env`/Keychain/App Store Connect API key env vars | Нет. |

### End-to-end поток

1. **macOS build (maintainer Mac).** `scripts/build-release.sh` строит `.app`, подписывает/нотаризует, собирает DMG. Если есть `keys/updater.key`, создаёт `target/release/bundle/updater/NexusVL_<ver>_aarch64.app.tar.gz` и `.sig` через `sign-update.sh`, проверяет `check-update-package.sh`.
2. **Win/Linux build (GitHub Actions).** `release-winlinux.yml` собирает NSIS/deb/AppImage, печатает `CAPTAE-SHA256 ...` в logs/summary, загружает assets в draft Release при `upload=true`.
3. **Maintainer signing (ручное, macOS).** `scripts/release-sign-updates.sh <tag> [--run <id>]`:
   - проверяет, что Release — **draft**;
   - берёт локальный macOS updater pkg+sig;
   - скачивает Win/Linux assets из draft Release;
   - сверяет SHA256 с `CAPTAE-SHA256` из logs `release-winlinux.yml`;
   - подписывает Win/Linux assets `sign-update.sh` (tauri-cli signer sign --app-version);
   - генерирует `latest.json` с 4 платформами, URL = `https://github.com/<repo>/releases/download/<tag>/<asset>`;
   - загружает `mac pkg+sig`, `win/linux sigs`, `latest.json`;
   - скачивает все Release assets и пересобирает `SHA256SUMS.txt`.
4. **Publish draft Release.** Только после публикации endpoint `.../releases/latest/download/latest.json` становится актуальным для пользователей (скрипт это явно пишет).

## Что ручное сейчас

- Запуск macOS signed build на maintainer Mac (есть ключи/cert/notary).
- Наличие `keys/updater.key` + пароль в Keychain на той же Mac.
- Запуск `release-sign-updates.sh` после того, как draft Release содержит Win/Linux assets и macOS updater pkg уже собран локально.
- Выбор правильного `--run` при неоднозначных CI runs (скрипт может сам искать последние 5 успешных, но лучше явно указывать).
- Проверка draft Release перед публикацией.
- Публикация Release (делает `latest.json` видимым для updater).

## Что можно автоматизировать (осторожно)

| Идея | Возможность | Ограничение |
|---|---|---|
| CI gate/checklist в release workflows | Высокая | Можно добавить step summary/warning: "updater metadata not published". Безопасно. |
| Отдельный workflow `publish-updater-metadata` | Средняя | Нужен доступ к updater private key. **Ключ нельзя класть в обычные CI secrets без сильного hardening**; лучше self-hosted trusted runner/HSM/Vault/short-lived signing service. |
| Авто-проверка наличия latest.json+4 sig после publish | Высокая | Можно workflow на `release.published`: проверить endpoint, 4 platform keys, валидность sig/pubkey/version. |
| Авто-подбор CI run id по tag/SHA | Средняя | Улучшение `release-sign-updates.sh`; нужно связывать run с tag/commit. |
| Draft-release guard | Высокая | Уже частично есть: script отказывается работать не на draft. Можно добавить guard в upload jobs. |
| Полностью автоматическая подпись updater в GitHub-hosted CI | Низкая/нежелательная | Противоречит DESIGN §15: private key only on maintainer machine, never in CI. |

## Что будет, если пропустить

Если Release опубликован, но `latest.json`/`.sig` не сгенерированы и не загружены (или `latest.json` не содержит нужную платформу):

- Установленные клиенты **не увидят обновление** через встроенный updater. Endpoint `.../releases/latest/download/latest.json` будет 404 или устаревшим.
- Ручная установка из Release assets возможна, но авто-update канал сломан.
- Для 0.3.0 это означает: пользователи 0.2.x/предыдущих сборок не получат авто-обновление до 0.3.0, пока updater metadata не будет опубликована корректно.
- Если опубликовать неправильный `latest.json` (не все 4 платформы, плохой URL/signature/version mismatch), Tauri updater может отказать всем платформам. `release-sign-updates.sh` частично защищает от этого проверками.

## 0.4.0 checklist

### Перед сборкой
- [ ] `tauri.conf.json` version = `0.4.0`; tag `v0.4.0` согласован.
- [ ] `plugins.updater.pubkey` соответствует имеющемуся `keys/updater.key`.
- [ ] `plugins.updater.endpoints` указывает на правильный GitHub repo latest.json.
- [ ] Draft GitHub Release `v0.4.0` создан (не publish).

### Сборка артефактов
- [ ] macOS: maintainer Mac, `scripts/build-release.sh` с valid Developer ID/notary credentials; получен `target/release/bundle/updater/NexusVL_0.4.0_aarch64.app.tar.gz` и `.sig`.
- [ ] Win/Linux: `release-winlinux.yml` запущен для `v0.4.0` с `upload=true`; в draft Release есть `NexusVL_0.4.0_x64-setup.exe`, `NexusVL_0.4.0_amd64.deb`, `NexusVL_0.4.0_amd64.AppImage`.
- [ ] Сохранён `CAPTAE-SHA256` summary / run id для Win/Linux.

### Updater signing / metadata
- [ ] На maintainer Mac доступны: `keys/updater.key`, Keychain password / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, `gh` auth, tauri-cli >= 2.12.
- [ ] Запущен `scripts/release-sign-updates.sh v0.4.0 --run <winlinux-run-id>`.
- [ ] Скрипт проверил: draft release; SHA256 Win/Linux assets == CI logs; 4 platform sigs созданы; `latest.json` содержит `darwin-aarch64-app`, `windows-x86_64-nsis`, `linux-x86_64-appimage`, `linux-x86_64-deb`.
- [ ] В draft Release загружены: `NexusVL_0.4.0_aarch64.app.tar.gz`, `.sig` для 4 платформ, `latest.json`, обновлённый `SHA256SUMS.txt`.

### Проверка перед публикацией
- [ ] `check-update-sig.py`/`check-update-package.sh` PASS для macOS updater pkg.
- [ ] `latest.json` вручную проверен: version `0.4.0`, URLs на `v0.4.0`, все 4 signatures непустые.
- [ ] Локальная тестовая проверка updater: `--no-upload`/локальный base-url или test endpoint с старой установленной версией (DESIGN §15.7).
- [ ] Проверено, что publish произойдёт только после наличия latest.json+sig.

### После публикации
- [ ] Опубликовать draft Release.
- [ ] Проверить `https://github.com/ykbojak-alt/nexusvl-nexus/releases/latest/download/latest.json` отдаёт 200 и содержит 4 платформы.
- [ ] Smoke: установленная старая версия видит 0.4.0 update; скачивание/подпись/установка проходят на целевой платформе.

## Bottom line

- **Ключ:** private minisign/Tauri key в `keys/updater.key` (gitignored), пароль в macOS Keychain; public key в `tauri.conf.json`. Ключ не в CI.
- **Для 4 платформ:** нужен macOS updater tar.gz+sig + Win/Linux package sigs + `latest.json` с 4 обязательными ключами. Делает `release-sign-updates.sh`.
- **0.3.0 пропуск:** авто-updater для пользователей не сработает до публикации корректного `latest.json`/sig.
- **0.4.0:** не публиковать Release до прохождения updater-sign checklist; добавить post-publish проверку latest.json endpoint.
