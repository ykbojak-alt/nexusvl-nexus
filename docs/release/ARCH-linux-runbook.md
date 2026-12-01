# ARCH Linux runbook — NexusVL 0.3.0 (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Репозиторий не изменялся; сборка не запускалась.

## Scope

Runbook для Linux-релиза NexusVL 0.3.0: что нужно для `.deb` и `.AppImage`, builder/зависимости, подпись/updater, ручные шаги. Источники: `scripts/build-release-linux.sh`, `scripts/fetch-sidecars-linux.sh`, `scripts/check-bundle-linux.sh`, `scripts/gen-appimage-libs.sh`, `.github/workflows/release-winlinux.yml` (job `linux`), `apps/desktop/src-tauri/tauri.release.linux.conf.json`, `apps/desktop/src-tauri/tauri.release.linux-appimage.conf.json`, `docs/DESIGN.md` §14-15, `scripts/release-sign-updates.sh`.

## Current state / важные факты

- **Workflow:** `.github/workflows/release-winlinux.yml`, job `linux`, `runs-on: ubuntu-22.04`, `workflow_dispatch` inputs `tag`, `upload`. Шаги: checkout, rust stable, rust-cache, node 22, `scripts/build-release-linux.sh --install-deps`, SHA256 summary (`CAPTAE-SHA256`), upload artifacts `deb/*.deb` + `appimage/*.AppImage`, optional `gh release upload`.
- **Builder baseline:** Ubuntu 22.04 (glibc 2.35). `build-release-linux.sh` предупреждает, если glibc не 2.35: пакет, собранный на более новой glibc, может не запуститься на старых дистрибутивах.
- **Артефакты:** `target/release/bundle/deb/NexusVL_<ver>_amd64.deb`, `target/release/bundle/appimage/NexusVL_<ver>_amd64.AppImage`.
- **Updater:** pubkey/endpoint в `apps/desktop/src-tauri/tauri.conf.json` (тот же GitHub `latest.json`). `check-bundle-linux.sh` проверяет bundle type marker (`__TAURI_BUNDLE_TYPE_VAR_DEB` / `_APP`), pubkey, endpoint, `yt-dlp/version.txt`. Подписи update artifacts для Linux делают maintainer скриптом `scripts/release-sign-updates.sh` (подписывает `.deb` и `.AppImage`, добавляет `linux-x86_64-deb` и `linux-x86_64-appimage` в `latest.json`). Приватный updater key не в CI.
- **Linux code signing пакетов:** в репозитории нет GPG/apt repo signing flow для `.deb` или AppImage signing; CI не подписывает пакеты. Доверие/распространение — через GitHub Release checksums + updater signatures в `latest.json`.

## Что нужно для .deb / .AppImage

| Область | Требование | Где/как |
|---|---|---|
| Runner/OS | Ubuntu 22.04 x86_64 для официального пакета (glibc 2.35 baseline) | `release-winlinux.yml`, `build-release-linux.sh` |
| Rust | stable, tauri-cli >= 2.12.6 (скрипт ставит 2.12.6 при `--install-deps`) | workflow/build script |
| Node | Node 22, `npm ci` при отсутствии `apps/desktop/node_modules/.package-lock.json` | workflow/build script |
| Системные пакеты | WebKitGTK/GTK/ayatana-appindicator/librsvg/ssl/xdo, build tools, curl/unzip/xz/gpg/perl/pkg-config/python3/file, xdg-utils, squashfs-tools, desktop-file-utils, appstream, GStreamer base/good/libav | `build-release-linux.sh --install-deps` |
| Sidecars | yt-dlp 2026.10.26 dir zip, deno 2.9.8, ffmpeg/ffprobe BtbN n9.0.2-39-g7adfbe40dc, aria2c 1.37.0 из source+static deps, nexusvl-cli | `scripts/fetch-sidecars-linux.sh` |
| Tauri linux config | `tauri.release.linux.conf.json`: resources flat в `/usr/lib/NexusVL/`, deb depends, desktopTemplate, AppStream metainfo, AppImage bundleMediaFramework | `apps/desktop/src-tauri/tauri.release.linux.conf.json` |
| AppImage repack | Вторая pass `tauri.release.linux-appimage.conf.json` убирает sidecar resources; после linuxdeploy sidecars копируются в squashfs-root и AppImage пересобирается тем же runtime/compression | `build-release-linux.sh` |
| Проверка | `scripts/check-bundle-linux.sh` на deb+AppImage | build script вызывает автоматически |

## Ключевые скрипты и роль

- `scripts/build-release-linux.sh` — основной Linux релизный оркестратор: проверка Linux/tauri-cli/инструментов, warning по glibc, remap-path-prefix для Rust/C/C++, `npm ci` при необходимости, `fetch-sidecars-linux.sh`, `cargo tauri build --config tauri.release.linux.conf.json --bundles deb`, AppImage two-pass (без sidecars для linuxdeploy, затем repack со sidecars в `usr/lib/NexusVL/`), `check-bundle-linux.sh`.
- `scripts/fetch-sidecars-linux.sh` — готовит `apps/desktop/src-tauri/binaries/linux/{bin,yt-dlp}`: yt-dlp linux zip (SHA2-256SUMS + gpg sig yt-dlp public key), deno (pinned SHA256 + official sha256sum), ffmpeg/ffprobe (BtbN checksums), aria2c собирается из source со статическими зависимостями (OpenSSL no-module, c-ares, zlib, expat, SQLite) с pinned checksums; собирает `nexusvl-cli`.
- `scripts/check-bundle-linux.sh` — read-only проверка deb/AppImage: размер/метаданные/зависимости, sidecars present+versions+smoke в чистом env, aria2c только glibc deps, max GLIBC <= 2.35, ffmpeg libass, deno JS, no /usr/bin sidecar conflicts, no mock/dev/maps, no debug hooks/local home paths, extension parity, licenses/THIRD_PARTY_NOTICES parity, AppImage system libs listed in `linux-appimage-libs.md`, desktop/appstream validation, updater bundle type marker/pubkey/endpoint/yt-dlp version.txt.
- `scripts/gen-appimage-libs.sh` — на Ubuntu/пакетной машине генерирует `licenses/linux-appimage-libs.md` и `licenses/linux-appimage-copyright.txt` по фактическим bundled ELF в AppImage(ах); запускать при смене bundling machine/Tauri/GTK/GStreamer stack, commit results.
- `scripts/release-sign-updates.sh` — maintainer post-release: берёт локальный macOS updater pkg, скачивает Win/Linux assets из draft Release, сверяет SHA256 с CI `CAPTAE-SHA256`, подписывает Win/Linux update artifacts (включая `.deb` и `.AppImage`), генерирует `latest.json` с 4 платформами, загружает sigs/latest.json и пересобирает `SHA256SUMS.txt`.

## Пошаговый runbook

### A. Стандартный CI путь (рекомендуемый для сборки артефактов)

1. Убедиться, что tag/release подготовлен (draft release если будет upload).
2. GitHub Actions -> `Release (Windows / Linux)` -> Run workflow. Inputs: `tag` (например `v0.3.0`), `upload=true` если нужно прикрепить к Release.
3. Job `linux` на `ubuntu-22.04` выполнит `scripts/build-release-linux.sh --install-deps`.
4. Проверить artifacts: `nexusvl-linux` (`*.deb`, `*.AppImage`), SHA256 summary со строками `CAPTAE-SHA256 ...`.
5. Если `upload=true`, assets прикрепятся к Release через `gh release upload --clobber`.

### B. Локальная/ручная сборка на Ubuntu 22.04 (если CI недоступен)

```bash
# Ubuntu 22.04 x86_64, из корня repo
scripts/build-release-linux.sh --install-deps
# или без deps install, если окружение уже готово:
scripts/build-release-linux.sh
```

Ожидаемые итоги: `target/release/bundle/deb/NexusVL_0.3.0_amd64.deb`, `target/release/bundle/appimage/NexusVL_0.3.0_amd64.AppImage`, check-bundle-linux PASS.

### C. Preflight перед релизом

1. Версия/метаданные: `tauri.conf.json` 0.3.0, updater pubkey/endpoint, LICENSE/THIRD_PARTY_NOTICES/licenses.
2. Закрыть source blockers (local paths/notices/extension parity) до сборки.
3. Проверить `tauri.release.linux.conf.json`: deb depends, desktop template, AppStream metainfo, AppImage bundleMediaFramework, resources layout.
4. Убедиться, что `licenses/linux-appimage-libs.md`/`.txt` актуальны для текущего AppImage bundling stack. Если менялась Ubuntu/Tauri/GTK/GStreamer bundling среда — регенерировать на Ubuntu 22.04: `scripts/gen-appimage-libs.sh <new.AppImage> [<previous-release.AppImage>]`, закоммитить результат.
5. Для updater: draft Release должен существовать до публикации `latest.json`.

### D. Updater / подпись update artifacts (ручной maintainer шаг)

1. Linux пакеты должны быть в draft Release (из CI job или ручного upload). CI печатает `CAPTAE-SHA256`.
2. На maintainer Mac (где `keys/updater.key`): запустить `scripts/release-sign-updates.sh v0.3.0 [--run <release-winlinux run id>]`. Скрипт:
   - проверяет draft release;
   - скачивает Windows/Linux assets;
   - сверяет SHA256 с CI logs;
   - подписывает `.deb` и `.AppImage` update signatures;
   - генерирует `latest.json` с `linux-x86_64-deb` и `linux-x86_64-appimage` (+ mac/win);
   - загружает sigs/latest.json и пересобирает `SHA256SUMS.txt`.
3. Опубликовать draft release только после проверки assets/sigs/latest.json. До публикации updater не увидит новую версию.

## Ручные шаги (обязательно)

- Запуск workflow / контроль tag+draft release (ручной `workflow_dispatch`).
- Проверка CI SHA256 и артефактов перед публикацией.
- Maintainer updater signing на машине с `keys/updater.key` (`release-sign-updates.sh`); ключ не в CI.
- При изменении AppImage bundled libs: запустить `gen-appimage-libs.sh` на Ubuntu 22.04, проверить и закоммитить лицензии.
- Smoke test на реальных Linux VM/дистрибутивах (DESIGN §14.8): Ubuntu 22.04+/Debian 12/Fedora 39+ по целевой матрице, установка deb, запуск AppImage, native host, updater, WebKitGTK/GStreamer playback, file manager integration.
- Решение по распространению/доверию: репозиторий сейчас даёт GitHub Release assets + checksums + Tauri updater signatures; отдельной GPG-подписи `.deb`/APT repo flow в скриптах нет.

## Проверки перед публикацией

- `scripts/check-bundle-linux.sh <deb> <AppImage>` PASS. Особое внимание: секции 2 (sidecars/versions/GLIBC/aria2 deps), 3 (no /usr/bin conflicts), 5 (debug hooks/home paths), 6 (extension parity), 7 (LICENSE/licenses/THIRD_PARTY_NOTICES/AppImage libs), 8 (desktop/appstream), 9 (updater bundle type/pubkey/endpoint/version.txt).
- `CAPTAE-SHA256` в CI summary совпадает с фактическими файлами Release.
- `latest.json` после `release-sign-updates.sh` содержит `linux-x86_64-deb` и `linux-x86_64-appimage` с корректными URL/signature.
- Ручной smoke: deb устанавливается на чистой Ubuntu 22.04, AppImage запускается с `chmod +x`, sidecars/ffmpeg subtitles/deno/aria2/yt-dlp работают, updater видит правильный пакет для типа установки.

## Риски / пробелы

- **glibc drift:** сборка не на Ubuntu 22.04 может дать `GLIBC_x.yy not found` на целевых дистрибутивах; check-bundle ловит max GLIBC > 2.35.
- **AppImage system libs/license drift:** bundled GTK/GStreamer/libs зависят от build machine; нужно держать `linux-appimage-libs.md`/copyright актуальными через `gen-appimage-libs.sh`.
- **No package GPG/APT repo signing in repo:** `.deb` не подписан dpkg-sig/apt repo keyflow в текущих scripts; есть checksums + Tauri updater signatures. Если нужен официальный APT repo, это отдельная задача.
- **AppImage repack complexity:** build-release-linux делает двухфазную сборку и ручной repack squashfs; любые изменения Tauri bundler/AppImage layout нужно валидировать.
- **Updater private key outside CI:** Linux updater signatures публикуются только maintainer шагом; без `release-sign-updates.sh` релизные пакеты могут быть в Release, но `latest.json`/sig не обновлены.
- **Тестирование только на CI runner недостаточно:** DESIGN §14.8 требует реальных VM для installer/updater/native host/window chrome/file manager integration.

## Рекомендуемый минимальный go/no-go для 0.3.0 Linux

- Go: Ubuntu 22.04 build, `check-bundle-linux.sh` PASS на deb+AppImage, SHA256 совпадают, `latest.json` содержит `linux-x86_64-deb` и `linux-x86_64-appimage`, smoke на чистой Ubuntu 22.04.
- No-go: GLIBC > 2.35, missing/conflicting sidecars, AppImage libs не покрыты лицензиями, desktop/appstream fail, updater marker/pubkey/endpoint mismatch, missing latest.json sigs.
