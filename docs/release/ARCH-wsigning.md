# ARCH Windows/macOS code signing research — NexusVL public release (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only research. Цены/политики могут меняться; проверено по официальным источникам на дату отчёта.

## Scope

Варианты подписи Windows-кода для NexusVL (SmartScreen warn сейчас): OV/EV cert vs Azure Artifact Signing (бывш. Trusted Signing) vs self-signed+reputation — цены, процесс, что реально снимает SmartScreen, применимость для open-source. Плюс macOS Developer ID ($99/год Apple) и notarization — что уже покрыто runbook'ом. Итог: рекомендация минимального бюджета для публичного релиза.

## TL;DR / рекомендация минимального бюджета

| Цель | Рекомендуемый минимум | Ориентир бюджета/год | Что даёт |
|---|---|---:|---|
| Публичный Windows release без Store | **Azure Artifact Signing** (если eligibility подходит) иначе **OV cert** | ~$120/год (Azure Basic $9.99/мес) или ~$150-300/год+HSM/token у CA | Подписанный Authenticode; SmartScreen репутация накапливается со временем, **не мгновенно** |
| Публичный macOS release | **Apple Developer Program + Developer ID + notarization** | **$99/год** | Подписанный+notarized DMG/app; Gatekeeper принимает без "Open Anyway" танцев после notarization/stapling |
| Open-source Windows, минимальный cash | **SignPath Foundation** (если проект проходит eligibility) | $0 (если одобрят) | OV-level signing через managed pipeline; SmartScreen всё равно reputation-based |
| Не рекомендовать | **EV только ради SmartScreen**, **self-signed для публичной дистрибуции** | $400+/год впустую / $0 но плохой UX | EV не даёт instant SmartScreen bypass с 2024; self-signed даёт сильный блок |

**Практический минимум для публичного NexusVL вне Store:** **$99/год Apple + ~$120/год Azure Artifact Signing** = **~$219/год** (плюс налоги/региональные нюансы), если NexusVL/издатель проходит eligibility Azure Artifact Signing. Если не проходит — **$99/год Apple + ~$150-300/год OV cert** (+ стоимость HSM/token/cloud signing, если не включено). Store-distribution MSIX может убрать Windows signing cost, но меняет канал дистрибуции.

## Источники (проверено)

- Microsoft Learn, Code signing options: https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options (updated 2026-10-29/2026-11-10 metadata on page)
- Microsoft Learn, SmartScreen reputation: https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation (updated 2026-05-04/2026-08-17 metadata on page)
- Apple Developer Program, Membership Details: https://developer.apple.com/programs/whats-included/
- Внутренний NexusVL runbook: `D:\nexus\reports\ARCH-macos-runbook.md` (2026-11-30)

## Windows: варианты

### Сравнение

| Вариант | Ориентир цены | Процесс получения | SmartScreen реально | Для open-source | Вывод |
|---|---|---|---|---|---|
| **Microsoft Store (MSIX)** | Free | Регистрация developer account, публикация MSIX; Store re-signs | **Нет warning** для Store MSIX | Возможно, но это Store канал | Лучший UX, но не "просто скачать exe/dmg с GitHub" |
| **Azure Artifact Signing** (бывш. Trusted Signing) | ~**$9.99/мес** Basic (MS Learn) | Azure tenant/subscription, identity validation (несколько business days), certificate profile, RBAC; интеграция с CI/CD (GitHub Actions/Azure DevOps/SignTool) | **Не мгновенно.** Новые файлы могут показывать warning, пока репутация накапливается; постоянная publisher identity помогает переносить репутацию | OSS проект может использовать, если legal entity/individual проходит eligibility | **Лучший non-Store default** при eligibility |
| **OV certificate (DigiCert/Sectigo/GlobalSign и др.)** | ~**$150-300/год** типично (MS Learn); фактически зависит от CA/HSM/cloud signing | CA identity validation организации/физлица, выпуск cert, приватный ключ в HSM/hardware token по CA/B Forum (с June 2023), настройка SignTool/CI | **Не мгновенно.** Та же модель репутации, что и Azure Artifact Signing | Можно, но дороже/сложнее с HSM; для OSS без юрлица бывает неудобно | Запасной вариант, если Azure Artifact Signing недоступен |
| **EV certificate** | ~**$400+/год** (MS Learn) | Более строгая identity validation, hardware token/HSM | **Не даёт instant bypass с 2024.** Та же репутация, что OV | Не даёт спец. преимущества OSS | **Не платить премию ради SmartScreen** |
| **Self-signed** | Free | Создать cert локально | **Сильный блок/warning** для публичных пользователей; как unsigned/self-signed в таблице MS | Только dev/test/internal | **Не для публичного релиза** |
| **Unsigned** | Free | Ничего | **Сильный SmartScreen block** | Плохой UX/доверие | **Не для публичного релиза** |

### Ключевые факты по SmartScreen (Microsoft Learn)

- SmartScreen смотрит на **publisher reputation** и **file hash reputation**.
- Даже подписанный новый бинарь может показывать warning, пока репутация не накопится.
- **EV больше не даёт instant SmartScreen bypass** (поведение убрано в 2024 по MS page). EV может быть нужен для procurement/других trust contexts, но не для SmartScreen.
- Подписывать **каждый релиз одной и той же publisher identity** важно: репутация может переноситься на новые файлы, подписанные тем же trusted certificate/identity.
- Точного публичного порога нет; репутация строится органически (weeks/hundreds of clean installs — ориентир из MS SmartScreen page). Не обещать пользователям "warning исчезнет сразу".
- Store MSIX — самый простой способ убрать SmartScreen warnings.

### Azure Artifact Signing — детали для планирования

- **Цена:** ~ $9.99/мес (MS Learn). Проверять актуальный pricing: https://azure.microsoft.com/pricing/details/artifact-signing/
- **Eligibility/география (MS Learn):** организации — USA, Canada, EU, UK; individual developers — USA, Canada. Для individual вне этих регионов MS Learn прямо направляет в OV cert.
- **Процесс:** создать Azure Artifact Signing account, пройти identity validation, создать certificate profile, назначить роль `Trusted Signing Certificate Profile Signer` (названия в docs могут обновляться), подписывать через SignTool/Azure tooling/GitHub Actions/Azure DevOps.
- **Плюсы:** нет физического USB token, удобно для CI/CD, дешевле традиционных OV/EV в типичном случае.
- **Минусы:** географическое ограничение; initial SmartScreen warnings возможны; зависимость от Azure account/billing; нужно аккуратно хранить Azure credentials.

### OV cert — когда выбирать

- Нужен, если Azure Artifact Signing недоступен по региону/типу субъекта.
- Нужен, если enterprise/customer требует конкретный CA.
- Учитывать: CA/B Forum требует HSM/hardware token для private key (MS Learn). Это усложняет CI: нужен cloud HSM, USB token на signing machine, или CA cloud signing service.
- Цена выше Azure Artifact Signing и часто есть доп. стоимость token/cloud signing.

### Open-source нюанс

- **SignPath Foundation** (https://signpath.io) упоминается в MS Learn как вариант free code signing для qualifying open-source projects, "OV-level certificate signing through a managed pipeline". Нужно отдельно проверить eligibility, ограничения (имя publisher, процесс review/build, support для Windows installers/NSIS). Для NexusVL это потенциальный $0 вариант, но не "drop-in".
- Azure Artifact Signing для OSS возможен при eligibility, но не бесплатный.
- Self-signed для OSS/public download плохой UX и не снимает SmartScreen.

## macOS: Developer ID + notarization

### Что нужно

- **Apple Developer Program:** $99/год, или local currency equivalent (Apple). Fee waiver возможен для eligible nonprofits/accredited educational institutions/government entities — обычный indie/коммерческий проект обычно платит.
- **Developer ID Application certificate** для подписи Mac software, распространяемого вне Mac App Store.
- **Notarization** через Apple notary service (notarytool/Xcode flow), hardened runtime, secure timestamp, корректные entitlements.
- **Stapling** ticket в app/DMG для offline-friendly Gatekeeper проверки.

### Что уже покрыто в NexusVL runbook

`D:\nexus\reports\ARCH-macos-runbook.md` уже покрывает:

- Текущее состояние: `release-macos.yml` строит **unsigned/adhoc DMG без notarization** (`CAPTAE_SIGN_IDENTITY="-"`); пользователи увидят Gatekeeper предупреждение.
- Нужный путь для доверенного релиза: maintainer Mac, Developer ID cert в keychain, App Store Connect API key/notarytool profile, `scripts/build-release.sh` -> `sign-macos.sh` -> notarize+staple app+DMG, `check-bundle.sh`.
- Updater/artifacts: macOS updater `.app.tar.gz` создаётся build-release.sh при наличии `keys/updater.key`; публичный ключ в `tauri.conf.json`.
- Ручные шаги: cert, notary credentials, updater key, smoke test на чистом Mac.

**Не покрыто/вне runbook:** сам факт оплаты $99/год Apple Program (упомянут косвенно), Apple account/org enrollment/D-U-N-S для organization, CI self-hosted signed runner реализация, yearly renewal operations.

## Минимальный бюджет для публичного релиза

### Вариант A — рекомендованный pragmatic

- Apple Developer Program: **$99/год**.
- Azure Artifact Signing Basic: **~$9.99/мес (~$120/год)**, если eligibility подходит.
- **Итого: ~$219/год + налоги**.

Даёт: notarized macOS DMG + подписанный Windows installer с накапливаемой SmartScreen reputation. Не даёт: мгновенное отсутствие SmartScreen warning на первых Windows загрузках.

### Вариант B — если Azure Artifact Signing недоступен

- Apple Developer Program: **$99/год**.
- OV code signing cert: **~$150-300/год** + возможный HSM/token/cloud signing.
- **Итого: ~$249-399+/год**.

### Вариант C — OSS/минимальный cash, если одобрят

- Apple Developer Program: **$99/год** (waiver только для eligible org types).
- SignPath Foundation: **$0** при одобрении OSS проекта.
- **Итого: ~$99/год + время на approval/process**.

Риск: зависимость от eligibility/процесса SignPath; всё равно SmartScreen reputation-based.

### Вариант D — не делать

- $0 на подпись. Результат: Gatekeeper/SmartScreen warnings, плохой trust, худшая конверсия установки. Для публичного релиза не рекомендовать.

## Checklist решения для NexusVL

- [ ] Подтвердить канал Windows: Store MSIX vs GitHub Release NSIS/EXE.
- [ ] Проверить Azure Artifact Signing eligibility (страна/тип субъекта: org US/CA/EU/UK, individual US/CA).
- [ ] Если Azure недоступен — запросить цены OV cert + HSM/cloud signing у 2-3 CA.
- [ ] Если OSS-путь интересен — проверить SignPath Foundation eligibility для NexusVL.
- [ ] Оформить/продлить Apple Developer Program ($99/год), подготовить Developer ID + notarization credentials по `ARCH-macos-runbook.md`.
- [ ] В release process зафиксировать: одинаковая publisher identity для всех Windows релизов; не ждать instant SmartScreen trust.
- [ ] Добавить в user-facing docs ожидание: первый запуск Windows может показать SmartScreen warning до накопления репутации.

## Bottom line

- **Windows:** Azure Artifact Signing — лучший non-Store default при eligibility (~$9.99/мес). OV — fallback. EV — не покупать ради SmartScreen. Self-signed — не для публики.
- **macOS:** Apple Developer Program $99/год + Developer ID + notarization уже разобран в runbook; это обязательный минимум для нормального публичного DMG.
- **Минимальный разумный бюджет:** ~$219/год (Apple + Azure Artifact Signing) при подходящей eligibility.
