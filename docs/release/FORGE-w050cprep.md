# FORGE — W-050-C-PREP: аудит code-signing потока для 0.5.0-C (read-only)

ОТ: FORGE (t2) -> КОМУ: ALICE (t1)
Дата: 2026-12-01
Волна: W-050-C-PREP (read-only) — код/CI/репо **не менялись**
HEAD: `e6da508`
Источники: `scripts/build-release.sh`, `sign-macos.sh`, `check-bundle.sh`,
`build-release-windows.ps1`, `check-bundle-windows.ps1`, `tauri.release.{windows,macos,linux}*.json`,
`apps/desktop/src-tauri/entitlements/`, `apps/desktop/src-tauri/windows/`,
`.github/workflows/{release-macos,release-winlinux}.yml`,
`docs/DESIGN.md §15`, `docs/ROADMAP-0.5.0.md`, `docs/release/ARCH-{wsigning,wupdaterci,macos-runbook}.md`

## 0. Главное

**macOS code signing + notarization уже ПОЛНОСТЬЮ реализованы в скриптах** —
не хватает только секретов/runner'а. **Windows Authenticode ОТСУТСТВУЕТ
полностью** — ни в одном скрипте/конфиге/воркфлоу нет шага подписи. Это и есть
реальный пробел пункта C.

Порядок с B жёсткий: **build → Code sign (C) → updater-sign `.sig` (B) → SHA256 →
latest.json.** Если перепутать — подпись апдейтера перестанет сходиться с хэшем
(см. §5, риск R-C1).

## 1. Что из assets уже есть

| Платформа | Что нужно для C | Состояние в репо | Готовность |
|---|---|---|---|
| **macOS** | Developer ID Application cert + notarytool creds → codesign (hardened runtime+timestamp) + notarize + staple | `build-release.sh:62-86` (identity/notary discovery), `:132-144` (sign+notarize app), `:167-174` (sign+notarize dmg), `sign-macos.sh` (deep sign фреймворков/сайдкаров/hardened runtime+entitlements+self-test), `check-bundle.sh:188-217` (валидирует Developer ID/hardened/timestamp/staple/Gatekeeper) | ✅ **код готов**, нужны secrets+runner |
| **Windows** | OV/EV cert → signtool Authenticode на `.exe` (NSIS) | **НЕТ**: нет `signtool`, нет `bundle.windows.signCommand`, нет шага в `build-release-windows.ps1`; `check-bundle-windows.ps1:148-152` только **Warn** на неподписанный (не Fail) | ❌ **отсутствует** |
| **Linux** | (опц.) GPG для AppImage/`.deb` | нет; для `latest.json`/песочницы не требуется | ➖ не блокер (C по ROADMAP — win+mac) |

**Вывод по assets:** macOS-пайплайн код-подписи **написан и проверяется** — его просто
не запускали с сертификатом (CI строит unsigned `CAPTAE_SIGN_IDENTITY="-"`).
Windows-пайплайн надо **писать с нуля**.

## 2. Куда вставлять (точки вставки)

### 2.1 macOS — уже встроено, нужны только env

`build-release.sh` сам подхватывает:
- `CAPTAE_SIGN_IDENTITY` (или auto-detect из `security find-identity`) — `:62-66`;
- notary: `CAPTAE_NOTARY_PROFILE` ИЛИ `CAPTAE_NOTARY_KEY`/`CAPTAE_NOTARY_KEY_ID`/`CAPTAE_NOTARY_ISSUER` — `:67-81`;
- зовёт `sign-macos.sh` (deep sign + self-test под hardened runtime) `:134`, `notarize`+`staple` `:135-140,168-173`;
- `check-bundle.sh` финально валидирует: Developer ID, team, hardened runtime, timestamp, staple, Gatekeeper `accepted (Notarized Developer ID)` `:188-217`.

**⇒ В `release-macos.yml` достаточно передать env-переменные** (сейчас `CAPTAE_SIGN_IDENTITY: "-"` — убрать, подать реальный identity + notary). Никакого нового кода.

### 2.2 Windows — два варианта вставки (выбрать один)

**Вариант W-tauri (нативный):** добавить в `tauri.release.windows.conf.json`:
```json
"windows": { "signCommand": "signtool sign /fd sha256 /tr http://timestamp... /td sha256 /f cert.pfx /p %PASS% %1" }
```
Tauri вызывает `signCommand` на каждый бинарь во время `cargo tauri build`. Требует
sigtool + temp PFX. Минус: секрет-управление внутри build-шага.

**Вариант W-postbuild (проще для OV/EV-провайдера):** отдельный шаг в
`build-release-windows.ps1` **после** `cargo tauri build` (`:94`) и **до** upload:
- либо `signtool sign` с PFX из секрета;
- либо `SignPath` CLI/token (если выберут SignPath Foundation — $0 для OSS).

Рекомендую **W-postbuild** — меньше связности с Tauri, легче менять провайдера,
и совпадает с порядком «C перед B» (exe подписан до updater-sign).

### 2.3 `check-bundle-windows.ps1` — поднять Warn→Fail

Сейчас `:150-151`: `Get-AuthenticodeSignature` → `Warn` если не подписан. После C
это должно стать **`Fail`** (exe обязан быть подписан), иначе релиз с неподписанным
exe пройдёт проверку молча. (mac `check-bundle.sh` уже Fail на отсутствие Developer ID.)

## 3. Какие secrets/vars нужны

### 3.1 macOS (выбор модели runner — из B / ARCH-wupdaterci §2)

| Secret/Var | Модель | Назначение |
|---|---|---|
| `CAPTAE_SIGN_IDENTITY` | обе | `Developer ID Application: …` или SHA-1 |
| `CAPTAE_NOTARY_PROFILE` | **M1** (self-hosted mac, keychain profile) | notarytool profile |
| `APPLE_CERTIFICATE_P12_BASE64`+`APPLE_CERTIFICATE_PASSWORD`+`KEYCHAIN_PASSWORD` | **M2** (hosted/ephemeral) | импорт cert в temp-keychain |
| `CAPTAE_NOTARY_KEY`(+`_KEY_ID`+`_ISSUER`) | **M2** | App Store Connect API key |

Owner подтвердил **mac runner есть** ⇒ предпочтительно M1 (меньше секретов).

### 3.2 Windows (OV/EV, **НЕ Azure Artifact Signing** — owner)

> ⚠️ Прямое расхождение в источниках: `ARCH-wsigning.md` рекомендует **Azure Artifact
> Signing** как дефолт (~$9.99/мес), а `ROADMAP-0.5.0` (owner) говорит **free OV/EV,
> EV NOT wanted**. Канон — **ROADMAP/owner**: free OV/EV, без Azure. ARCH-wsigning —
> историческое исследование (до решения owner).

| Secret | Назначение |
|---|---|
| `WINDOWS_CODESIGN_CERT_B64` + `WINDOWS_CODESIGN_CERT_PASSWORD` | PFX OV-сертификата (если PFX) |
| ИЛИ provider-specific (SignPath: `SIGNPATH_API_TOKEN`, `_ORGANIZATION_ID`, `_PROJECT_SLUG`, `_SIGNING_POLICY_SLUG`) | если SignPath Foundation ($0 OSS) |
| `WINDOWS_CODESIGN_TIMESTAMP_URL` (var) | RFC3161 timestamp (берётся у провайдера по умолчанию) |

Плюс **owner action:** Apple Developer Program **$99/год** (если ещё не активен);
получить/приложить OV-сертификат.

## 4. Cross-check с ROADMAP-0.5.0 пункт C

| Пункт ROADMAP C | Готовность / что делать |
|---|---|
| Windows Authenticode (free OV/EV cert) | ❌ писать с нуля (§2.2) + secrets (§3.2) |
| **EV NOT wanted** (no SmartScreen bypass since 2024) | ✅ учтено: не покупаем EV, OV достаточно |
| macOS Developer ID + notarization | ✅ код готов (§2.1), нужны cert+notary creds |
| Owner: «both certificates exist + Mac runner» | ⏳ подтвердить, что cert реально в наличии (owner action) |
| Exit criteria: «all Authenticode/Developer-ID signed, notarized macOS; check-bundle pass» | после C: `check-bundle-windows` Warn→Fail (§2.3); mac уже Fail-safe |
| ARCH-wsigning «Azure Artifact Signing default» | ⚠️ **перекрыто** решением owner (free OV/EV) — так и писать в docs |

## 5. Порядок C относительно B (критично)

Цепочка на платформу (правый порядок):
```
build артефакт → [C] Code sign (Authenticode / Developer ID) → [B] updater-sign .sig
      → SHA256 → latest.json (url+signature)
```
**Почему именно так:** `latest.json.platforms[k].signature` — это minisign-подпись
**файла**. Если сначала updater-sign неподписанный exe, а потом его же
Authenticode-sign — байты меняются → хэш в `.sig` перестаёт сходиться → клиент с
`requireSignedVersion` **отвергнет** апдейт. Поэтому **C строго до B**.

В чеклисте B (Фаза 3) шаг «Code sign NSIS .exe» уже стоит **перед** «Sign updater
artifacts» — C естественно встраивается туда без переделки B.

mac: `build-release.sh` уже соблюдает порядок — `sign-macos.sh` + notarize/staple
идут **до** создания `app.tar.gz` и его `sign-update.sh`. ✅ корректно по построению.

## 6. Риски

| # | Риск | Влияние | Мера |
|---|---|---|---|
| R-C1 | **Порядок C↔B перепутан** (updater-sign до Authenticode) | `.sig` не сходится с хэшем signed exe → апдейт отвергнут у всех | Строго C→B→SHA256 (§5); в CI зафиксировать порядок шагов |
| R-C2 | **Windows-подпись отсутствует** | SmartScreen блок, плохой UX; exit criteria C не выполнены | Реализовать §2.2 + secrets §3.2 |
| R-C3 | **Провайдер OV/EV не выбран** | нельзя подписать exe | Решить: SignPath Foundation ($0 OSS) vs платный OV (ARCH-wsigning §«Checklist») |
| R-C4 | **SmartScreen не мгновенный** | первый запуск всё равно предупредит (репутация копится weeks) | docs: не обещать мгновенно; одна publisher identity на все релизы (ARCH-wsigning) |
| R-C5 | **mac на hosted-runner без cert** | подпись/нотаризация падают | self-hosted mac runner (M1) с keychain, или M2 ephemeral import |
| R-C6 | **check-bundle-windows Warn не Fail** | неподписанный exe пройдёт проверку | §2.3: Warn→Fail после включения C |
| R-C7 | **Док-конфликт** (ARCH-wsigning=Azure vs ROADMAP=free OV/EV) | неясно, что реализовывать | зафиксировать в docs: канон = free OV/EV (owner) |
| R-C8 | **D-U-N-S/org enrollment** (Apple org) или OV identity validation | задержка выпуска (дни) | начать enrollment заранее (owner action) |

## 7. Чеклист 0.5.0-C (по порядку)

### Фаза 0 — предусловия (owner)
- [ ] Подтвердить наличие: Apple Developer Program (активен, $99/год), Developer ID cert, OV cert Windows.
- [ ] Выбрать Windows-провайдера: **SignPath Foundation** ($0 OSS) или платный OV (PFX). **Не Azure**, **не EV**.
- [ ] Решить mac runner: self-hosted (M1) или hosted+M2 import.

### Фаза 1 — secrets (env `release`)
- [ ] macOS: `CAPTAE_SIGN_IDENTITY` + (`CAPTAE_NOTARY_PROFILE` | M2-набор).
- [ ] Windows: `WINDOWS_CODESIGN_CERT_B64`+`_PASSWORD` или `SIGNPATH_*`.
- [ ] Smoke: подписать тестовый файл, `Get-AuthenticodeSignature`=Valid (win); `codesign -dvv` показывает Developer ID (mac).

### Фаза 2 — macOS C (код уже есть)
- [ ] `release-macos.yml`: убрать `CAPTAE_SIGN_IDENTITY: "-"`, подать identity+notary env, `environment: release`.
- [ ] Прогнать: `build-release.sh` подписывает+нотаризует+staple; `check-bundle.sh` зелёный (Developer ID/Gatekeeper).

### Фаза 3 — Windows C (писать с нуля)
- [ ] `build-release-windows.ps1`: шаг подписи **после** build, **до** SHA256/updater (Вариант W-postbuild) — или `signCommand` в conf (W-tauri).
- [ ] `check-bundle-windows.ps1:150`: Warn→**Fail** на неподписанный exe.
- [ ] `release-winlinux.yml`: env секретов, `environment: release`; подпись перед SHA256.

### Фаза 4 — порядок в B
- [ ] Убедиться в CI: `Code sign` шаг идёт **до** `Sign updater artifacts` (B Фаза 3).
- [ ] `latest.json` signature соответствует **подписанному** файлу (smoke `check-update-sig.py` на signed exe).

### Фаза 5 — приёмка
- [ ] Windows exe: `Get-AuthenticodeSignature`=Valid, SmartScreen предупреждение допустимо (репутация).
- [ ] macOS: `spctl`=accepted (Notarized Developer ID), staple на app+dmg.
- [ ] Exit criteria ROADMAP C: все ассеты подписаны; check-bundle варианты зелёные.

## Bottom line

- **macOS C готов в коде** (`build-release.sh`+`sign-macos.sh`+`check-bundle.sh`) — нужны
  только secrets + runner; в воркфлоу убрать `CAPTAE_SIGN_IDENTITY:"-"`.
- **Windows C отсутствует** — писать с нуля (`W-postbuild` recommended) + secrets OV/EV;
  `check-bundle-windows` Warn→Fail.
- **Секреты:** mac M1-предпочтительно (keychain); Windows — free OV/EV (SignPath $0 или
  платный OV). **Не Azure, не EV** (решение owner; ARCH-wsigning — перекрыт).
- **Порядок C перед B жёсткий:** build → Code sign → updater-sign → SHA256 → latest.json;
  иначе `.sig` не сойдётся с хэшем signed exe (R-C1).
- **Owner actions до старта:** подтвердить cert'ы, выбрать Windows-провайдера, mac runner.
- Linux — вне C (GPG опционален, для B не нужен).
