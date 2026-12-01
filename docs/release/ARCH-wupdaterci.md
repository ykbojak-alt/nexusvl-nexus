# ARCH W-UPDATER-CI — GitHub Actions secrets + workflow design for signed `latest.json` (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Код/репо/CI/workflows **не изменялись**. Отчёт содержит точный план и предлагаемые diff'ы (не применять без отдельного решения).

## Scope / Inputs

Запрос ALICE: W-UPDATER-CI — конкретный дизайн GitHub Actions secrets + правки workflow: как подписывать `latest.json` в CI для win/linux (mac `app.tar.gz` через `build-release.sh`), генерация/назначение `keys/updater.key` пары, соответствие pubkey в `tauri.conf.json`. Output: точный план + предлагаемые diff'ы для `.github/workflows/release-winlinux.yml` и `release-macos.yml` (не применять, только отчёт).

Уточнения owner/ALICE, учтённые в дизайне:
- A) все 3 платформы (mac dmg + linux deb/AppImage + win nsis).
- B) signed `latest.json` для 4 платформ.
- C) code signing есть оба сертификата + mac runner; **Windows сертификат = бесплатный OV/EV (не Azure Artifact Signing)**.
- D) capptivo fork отклонён.
- E) recorder polish P3.
- **Updater key -> CI secrets (не Mac).**

## Current state (evidence)

| Область | Текущее состояние | Evidence |
|---|---|---|
| Updater endpoint/pubkey | `plugins.updater.pubkey` вшит, endpoint `.../releases/latest/download/latest.json`, `requireSignedVersion=true` | `apps/desktop/src-tauri/tauri.conf.json` |
| Updater artifacts config | `bundle.createUpdaterArtifacts` не задан | `tauri.conf.json` bundle |
| macOS release workflow | GitHub-hosted `macos-14`, unsigned DMG, `CAPTAE_SIGN_IDENTITY="-"`, нет updater signing, нет app.tar.gz.sig upload | `.github/workflows/release-macos.yml` |
| Win/Linux release workflow | Сборка NSIS/deb/AppImage, печатает `CAPTAE-SHA256`, upload assets; нет updater signing | `.github/workflows/release-winlinux.yml` |
| Local signing flow | `release-sign-updates.sh` требует draft release, локальный mac updater pkg, все 4 platform assets, CI SHA256 logs, `keys/updater.key` на Mac; генерирует 4-key `latest.json` | `scripts/release-sign-updates.sh` |
| Signing scripts | `sign-update.sh` берёт key из `CAPTAE_UPDATER_KEY`/`keys/updater.key`, password из `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` или macOS Keychain, вызывает `tauri signer sign --app-version`; `check-update-sig.py` сверяет sig/pubkey/version/file | `scripts/sign-update.sh`, `scripts/check-update-sig.py` |
| macOS build | `build-release.sh` создаёт `target/release/bundle/updater/NexusVL_<ver>_aarch64.app.tar.gz`, подписывает если есть updater key, проверяет `check-update-package.sh` | `scripts/build-release.sh` |
| Policy | DESIGN §15: updater private key kept only on maintainer machine, never in CI | `docs/DESIGN.md` §15 |

## Policy change (explicit)

Перенос updater private key в CI secrets — **осознанное изменение политики DESIGN §15** (owner decision C/updater key). До применения нужно обновить DESIGN §15 и ввести guardrails:

- Хранить ключи только в **GitHub Actions Environment secrets** (например environment `release`), не в repo/org-wide secrets без ограничения.
- Environment protection: required reviewers для production release, restrict to protected branches/tags (`v*`), запретить fork PRs.
- Workflow permissions minimal: `contents: write` только где нужно upload release assets; отдельные jobs без секретов по умолчанию.
- Не печатать secrets, не сохранять private key/password в artifacts/logs. Использовать temp file с `chmod 600`, удалять в `always()`.
- Audit: GitHub audit log / environment deployment history; опционально notify on release environment use.
- Рассмотреть future hardening: cloud KMS/HSM-backed signing, OIDC short-lived credentials, self-hosted isolated signer. Для текущего объёма CI secrets допустимы только с guardrails выше.

## Secrets design

### 1) Updater signing (Tauri minisign key) — required

| Secret | Type | Scope | Purpose | Notes |
|---|---|---:|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | Environment secret (`release`) | macOS + win/linux updater-sign jobs | Private updater key content (minisign/Tauri) | **Preferred format:** full private key text as generated/used by Tauri signer; passed via env to tauri-cli or written to temp file for `sign-update.sh`. Never commit. |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Environment secret (`release`) | macOS + win/linux updater-sign jobs | Password for updater private key | Required by `sign-update.sh` fallback; tauri signer also reads it. |

**Optional (not recommended):** `TAURI_SIGNING_PRIVATE_KEY_B64` if you prefer base64-encoded file content. Prefer plain secret content to avoid decode mistakes; if used, decode with `base64 -d`/PowerShell `[Convert]::FromBase64String`.

### 2) macOS code signing + notarization — required by scope C

Секреты зависят от того, где runs mac release (GitHub-hosted vs self-hosted mac runner). Owner сказал "mac runner есть" — рекомендуется self-hosted/protected mac runner с preinstalled cert в Keychain **или** ephemeral import в CI. Ниже два варианта.

**Variant M1 (preferred for self-hosted mac runner, least secret sprawl):** cert/notary credentials already in runner Keychain/profile; workflow sets only identity/profile names.
| Secret/Var | Type | Purpose |
|---|---|---|
| `CAPTAE_SIGN_IDENTITY` | env/var/secret | `Developer ID Application: ...` or SHA-1 |
| `CAPTAE_NOTARY_PROFILE` | env/var/secret | keychain notarytool profile name |

**Variant M2 (GitHub-hosted or ephemeral runner):** import cert and use App Store Connect API key.
| Secret | Purpose |
|---|---|
| `APPLE_CERTIFICATE_P12_BASE64` | Developer ID Application .p12, base64 |
| `APPLE_CERTIFICATE_PASSWORD` | .p12 password |
| `APPLE_API_KEY_P8_BASE64` or `CAPTAE_NOTARY_KEY` content/file | App Store Connect API key (.p8) |
| `APPLE_API_KEY_ID` / `CAPTAE_NOTARY_KEY_ID` | API key id |
| `APPLE_API_ISSUER` / `CAPTAE_NOTARY_ISSUER` | Issuer ID |
| `KEYCHAIN_PASSWORD` | Temporary CI keychain password |

`build-release.sh` already supports `CAPTAE_SIGN_IDENTITY`, `CAPTAE_NOTARY_KEY`, `CAPTAE_NOTARY_KEY_ID`, `CAPTAE_NOTARY_ISSUER`, `CAPTAE_NOTARY_PROFILE`. Align secret names to script inputs to minimize glue.

### 3) Windows code signing — required by scope C, **free OV/EV (not Azure Artifact Signing)**

Owner уточнил: Windows cert = бесплатный OV/EV, не Azure Artifact Signing. Конкретные secrets зависят от провайдера (Certum, SignPath OSS/free, etc.). **Не использовать Azure Trusted Signing/Artifact Signing** в дизайне. Generic shape:

| Secret | Purpose | Notes |
|---|---|---|
| `WINDOWS_CODESIGN_CERT_B64` or provider-specific token | Certificate/material or API token | For OV/EV PFX/token. Keep in `release` environment. |
| `WINDOWS_CODESIGN_CERT_PASSWORD` | Cert password, if PFX | Not needed for token-based providers. |
| `WINDOWS_CODESIGN_PROVIDER` / provider-specific secrets | Provider config | Example: SignPath `SIGNPATH_API_TOKEN`, `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_SIGNING_POLICY_SLUG`; or Certum SimplySign token + cert id. Exact names depend on chosen provider. |
| `WINDOWS_CODESIGN_TIMESTAMP_URL` (optional var) | RFC3161 timestamp | Default provider timestamp ok. |

**Design requirement:** Windows signing happens after NSIS bundle is built and before upload/publish; signed exe hash becomes the hash used for updater signing/latest.json. Do not sign an unsigned exe, then publish unsigned exe.

## Key generation / assignment / pubkey correspondence

### Generate new updater keypair (one-time, offline/secure machine)

Preferred (Tauri CLI, matches existing NexusVL scripts):

```bash
# On a secure maintainer machine, NOT in CI logs. Use tauri-cli >= 2.12.
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD='<strong-random-password>'
cargo tauri signer generate -w ./keys/updater.key

# Output prints public key string like:
# dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IC4uLgpSV1...
```

Checks:
- `keys/updater.key` is private; **never commit** (`keys/` already gitignored).
- Public key is the value for `tauri.conf.json -> plugins.updater.pubkey`.
- Password is stored in password manager and as `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` CI secret.

### Assign to CI

1. Create GitHub Environment `release` with required reviewers and branch/tag protection.
2. Add `TAURI_SIGNING_PRIVATE_KEY` = contents of `keys/updater.key`.
3. Add `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` = chosen password.
4. Ensure only release workflows/jobs can use `environment: release`.

### Correspondence with `tauri.conf.json`

`apps/desktop/src-tauri/tauri.conf.json` currently contains:

```json
"plugins": {
  "updater": {
    "pubkey": "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDUwN0MyQTlBRUQyNzEwREMKUldUY0VDZnRtaXA4VUNZNi9YU0wzd0ZIdHhycFY0MXRlUVBNeUs2VldFZlVKeUQwL3N0TTAwZSsK",
    ...
  }
}
```

Rules:
- **If reusing existing keypair:** copy existing private key+password into CI secrets; keep pubkey unchanged. Verify with `scripts/check-update-sig.py` on a known-good signed artifact.
- **If rotating keypair:** generate new keypair, update `plugins.updater.pubkey` in tauri.conf.json, release new app version signed with new pubkey. Old installed apps cannot trust signatures made by a new unrelated key unless migration strategy is planned. Rotation is a breaking updater trust event; avoid during 0.5.x unless necessary.
- Add CI guard: fail if public key derived from `TAURI_SIGNING_PRIVATE_KEY` does not match `tauri.conf.json` pubkey. (Can be done by `tauri signer sign` a temp file and `check-update-sig.py`, or by parsing pubkey; simplest is sign+verify smoke step.)

## Recommended CI flow

### Release order / orchestration

Because mac and win/linux are separate workflows today, use this order:

1. **Create draft GitHub Release** for tag `vX.Y.Z`.
2. **Run macOS workflow** (signed/notarized) with `upload=true`, `tag=vX.Y.Z`. It uploads DMG + updater `app.tar.gz` + `app.tar.gz.sig`.
3. **Run Windows/Linux workflow** with `upload=true`, `tag=vX.Y.Z`. It builds, signs code where applicable, signs updater artifacts for win/linux, uploads assets+sig, then runs `publish-updater-metadata` job that downloads mac updater assets from same draft release and generates/uploads `latest.json` + refreshed `SHA256SUMS.txt`.
4. **Manual smoke test** old installed client(s) against draft/local endpoint if possible.
5. **Publish draft release** — makes `/releases/latest/download/latest.json` live.

Alternative: consolidate into one orchestrator workflow (3 build jobs + 1 metadata job). Better long-term, but larger change; not required by requested diffs.

## How signing happens

### macOS (`release-macos.yml` + `build-release.sh`)

- `build-release.sh` already creates updater tar.gz and signs it when `keys/updater.key` exists (or `CAPTAE_UPDATER_KEY`). It calls `sign-update.sh`, which uses `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` or Keychain. In CI, provide password via env and write private key to temp file; set `CAPTAE_UPDATER_KEY`.
- Build-release also checks update package. Keep this check.
- Upload both `NexusVL_<ver>_aarch64.app.tar.gz` and `.sig` as artifacts and release assets.

### Windows/Linux (`release-winlinux.yml`)

- After build, locate updater artifacts:
  - Windows NSIS: `target/release/bundle/nsis/NexusVL_<ver>_x64-setup.exe`
  - Linux deb: `target/release/bundle/deb/NexusVL_<ver>_amd64.deb`
  - Linux AppImage: `target/release/bundle/appimage/NexusVL_<ver>_amd64.AppImage`
- Sign each with `scripts/sign-update.sh <file> <ver>` in an environment that has `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` and updater key file path (`CAPTAE_UPDATER_KEY`). Use tauri-cli already installed by build scripts.
- Verify each with `scripts/check-update-sig.py`.
- Upload `.sig` files to release. Keep CAPTAE-SHA256 logs for provenance.

### latest.json generation

- New script/job step generates `latest.json` with 4 required keys: `darwin-aarch64-app`, `windows-x86_64-nsis`, `linux-x86_64-appimage`, `linux-x86_64-deb`.
- For each, `url` points to `https://github.com/<repo>/releases/download/<tag>/<asset>` and `signature` is the content of corresponding `.sig`.
- Validate: all 4 present, signatures non-empty, URLs match tag, version matches tag/tauri.conf.
- Upload `latest.json` only to draft release. Do not publish automatically unless explicitly decided.
- Rebuild `SHA256SUMS.txt` from all release assets except `SHA256SUMS.txt` itself.

## Proposed diffs (do not apply)

> Diffs below are **proposed**. They are intentionally explicit; adapt secret names to the chosen Windows OV/EV provider and mac runner model. Review before applying.

### A. `.github/workflows/release-macos.yml` (proposed)

```diff
diff --git a/.github/workflows/release-macos.yml b/.github/workflows/release-macos.yml
index 1111111..2222222 100644
--- a/.github/workflows/release-macos.yml
+++ b/.github/workflows/release-macos.yml
@@
-name: Release (macOS)
-
-# Сборка macOS .dmg на GitHub-hosted раннере. Без подписи и без нотаризации:
-# на hosted-раннере нет ни сертификата Apple Developer, ни provisioning — установить
-# такой .dmg можно, но система один раз спросит «открыть?» (или придётся разрешить
-# в «Системные настройки › Конфиденциальность и безопасность»).
-#
-# Для подписанного и нотаризованного .dmg нужен self-hosted macOS-раннер с
-# сертификатом и App Store Connect API-ключом (docs/DESIGN.md §15, scripts/sign-macos.sh).
+name: Release (macOS)
+
+# Signed + notarized macOS release build. Requires protected `release` environment secrets.
+# Updater private key is CI secret by owner decision (2026-12-01); see docs/DESIGN.md §15 update.
+# Produces: DMG, updater app.tar.gz, app.tar.gz.sig.
@@
 permissions:
   contents: write
 
 concurrency:
   group: macos-dmg-${{ github.ref }}
   cancel-in-progress: false
 
 jobs:
   macos:
-    runs-on: macos-14          # Apple Silicon (arm64)
+    runs-on: [self-hosted, macOS, arm64]   # preferred: protected mac release runner with signing identity
+    environment: release
@@
       - name: Install tauri-cli
         run: cargo install tauri-cli --version 2.12.6 --locked
 
-      # build-release.sh сам вызывает scripts/fetch-sidecars.sh, собирает .app
-      # через `cargo tauri build --bundles app` и упаковывает .dmg через dmgbuild.
-      # CAPTAE_SIGN_IDENTITY=- — только локальная (adhoc) подпись, без нотаризации.
-      - name: Build DMG (unsigned)
-        env:
-          CAPTAE_SIGN_IDENTITY: "-"
-        run: scripts/build-release.sh
+      - name: Prepare updater signing key
+        shell: bash
+        env:
+          TAURI_SIGNING_PRIVATE_KEY: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY }}
+        run: |
+          set -euo pipefail
+          umask 077
+          KEY_FILE="$RUNNER_TEMP/updater.key"
+          printf '%s' "$TAURI_SIGNING_PRIVATE_KEY" > "$KEY_FILE"
+          chmod 600 "$KEY_FILE"
+          echo "CAPTAE_UPDATER_KEY=$KEY_FILE" >> "$GITHUB_ENV"
+
+      # build-release.sh fetches sidecars, builds .app, signs/notarizes (if identity+notary configured),
+      # creates updater .app.tar.gz and signs it when CAPTAE_UPDATER_KEY is present.
+      - name: Build DMG + updater artifact (signed)
+        env:
+          TAURI_SIGNING_PRIVATE_KEY_PASSWORD: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY_PASSWORD }}
+          CAPTAE_SIGN_IDENTITY: ${{ secrets.CAPTAE_SIGN_IDENTITY }}
+          # Variant M1: keychain profile preinstalled on self-hosted runner
+          CAPTAE_NOTARY_PROFILE: ${{ secrets.CAPTAE_NOTARY_PROFILE }}
+          # Variant M2 alternative: CAPTAE_NOTARY_KEY/_KEY_ID/_ISSUER
+        run: scripts/build-release.sh
@@
       - name: SHA256 of DMG
         run: |
           for f in target/release/bundle/dmg/*.dmg; do echo "NEXUSVL-SHA256 $(shasum -a 256 "$f" | cut -d' ' -f1)  $(basename "$f")"; done | tee -a "$GITHUB_STEP_SUMMARY"
+
+      - name: SHA256 of updater artifact
+        run: |
+          for f in target/release/bundle/updater/NexusVL_*_aarch64.app.tar.gz; do echo "CAPTAE-SHA256 $(shasum -a 256 "$f" | cut -d' ' -f1)  $(basename "$f")"; done | tee -a "$GITHUB_STEP_SUMMARY"
@@
       - uses: actions/upload-artifact@v4
         with:
           name: nexusvl-macos-dmg
-          path: target/release/bundle/dmg/*.dmg
+          path: |
+            target/release/bundle/dmg/*.dmg
+            target/release/bundle/updater/NexusVL_*_aarch64.app.tar.gz
+            target/release/bundle/updater/NexusVL_*_aarch64.app.tar.gz.sig
           if-no-files-found: error
@@
       - name: Attach to Release
         if: inputs.upload && inputs.tag != ''
         env:
           GH_TOKEN: ${{ github.token }}
         run: |
-          gh release upload "${{ inputs.tag }}" target/release/bundle/dmg/*.dmg --clobber
-          echo "::notice::DMG не подписан и не нотаризован — пользователи увидят предупреждение при первом запуске."
+          gh release upload "${{ inputs.tag }}" \
+            target/release/bundle/dmg/*.dmg \
+            target/release/bundle/updater/NexusVL_*_aarch64.app.tar.gz \
+            target/release/bundle/updater/NexusVL_*_aarch64.app.tar.gz.sig \
+            --clobber
+
+      - name: Cleanup updater key
+        if: always()
+        shell: bash
+        run: rm -f "$RUNNER_TEMP/updater.key"
```

**Notes for mac diff:**
- If you stay on GitHub-hosted `macos-14`, use Variant M2: import `.p12` into temporary keychain and provide notary API key env vars; do not rely on preinstalled keychain profile.
- `build-release.sh` already performs `check-update-package.sh`; keep it as gate.
- If cert/notary secrets are unavailable, fail early with clear message rather than silently producing unsigned DMG.

### B. `.github/workflows/release-winlinux.yml` (proposed)

```diff
diff --git a/.github/workflows/release-winlinux.yml b/.github/workflows/release-winlinux.yml
index 3333333..4444444 100644
--- a/.github/workflows/release-winlinux.yml
+++ b/.github/workflows/release-winlinux.yml
@@
 permissions:
   contents: write
 
 jobs:
   windows:
     runs-on: windows-2022
+    environment: release
     steps:
@@
       - name: 打包并检查
         shell: powershell
         run: powershell -ExecutionPolicy Bypass -File scripts\build-release-windows.ps1 -InstallTauriCli
+
+      # Windows code signing: FREE OV/EV certificate (NOT Azure Artifact Signing).
+      # Exact tool depends on provider (Certum/SignPath/etc.). Placeholder step:
+      - name: Sign Windows installer (OV/EV)
+        if: ${{ env.WINDOWS_CODESIGN_ENABLED == '1' }}
+        shell: powershell
+        env:
+          WINDOWS_CODESIGN_CERT_B64: ${{ secrets.WINDOWS_CODESIGN_CERT_B64 }}
+          WINDOWS_CODESIGN_CERT_PASSWORD: ${{ secrets.WINDOWS_CODESIGN_CERT_PASSWORD }}
+        run: |
+          # TODO: replace with provider-specific signing command.
+          # Must sign NSIS .exe before SHA256/updater signing/upload.
+          throw "Configure free OV/EV Windows signing provider before enabling WINDOWS_CODESIGN_ENABLED=1"
@@
       - name: SHA256
         shell: bash
         run: |
           cd target/release/bundle/nsis
           for f in *.exe; do echo "CAPTAE-SHA256 $(sha256sum "$f" | cut -d' ' -f1)  $f"; done | tee -a "$GITHUB_STEP_SUMMARY"
+
+      - name: Sign updater artifact (Windows NSIS)
+        shell: bash
+        env:
+          TAURI_SIGNING_PRIVATE_KEY: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY }}
+          TAURI_SIGNING_PRIVATE_KEY_PASSWORD: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY_PASSWORD }}
+        run: |
+          set -euo pipefail
+          umask 077
+          KEY_FILE="$RUNNER_TEMP/updater.key"
+          printf '%s' "$TAURI_SIGNING_PRIVATE_KEY" > "$KEY_FILE"
+          chmod 600 "$KEY_FILE"
+          export CAPTAE_UPDATER_KEY="$KEY_FILE"
+          TAG='${{ inputs.tag }}'
+          VER="${TAG#v}"
+          [ -n "$VER" ] || VER="$(python -c \"import json; print(json.load(open('apps/desktop/src-tauri/tauri.conf.json'))['version'])\")"
+          for f in target/release/bundle/nsis/*.exe; do
+            bash scripts/sign-update.sh "$f" "$VER"
+          done
+          rm -f "$KEY_FILE"
@@
       - uses: actions/upload-artifact@v4
         with:
           name: nexusvl-windows
-          path: target/release/bundle/nsis/*.exe
+          path: |
+            target/release/bundle/nsis/*.exe
+            target/release/bundle/nsis/*.exe.sig
           if-no-files-found: error
@@
       - name: 挂到 Release
         if: inputs.upload && inputs.tag != ''
         shell: bash
         env:
           GH_TOKEN: ${{ github.token }}
-        run: gh release upload "${{ inputs.tag }}" target/release/bundle/nsis/*.exe --clobber
+        run: gh release upload "${{ inputs.tag }}" target/release/bundle/nsis/*.exe target/release/bundle/nsis/*.exe.sig --clobber
 
   linux:
     runs-on: ubuntu-22.04
+    environment: release
     steps:
@@
       - name: SHA256
         run: |
           for f in target/release/bundle/deb/*.deb target/release/bundle/appimage/*.AppImage; do echo "CAPTAE-SHA256 $(sha256sum "$f" | cut -d' ' -f1)  $(basename "$f")"; done | tee -a "$GITHUB_STEP_SUMMARY"
+
+      - name: Sign updater artifacts (Linux deb+AppImage)
+        env:
+          TAURI_SIGNING_PRIVATE_KEY: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY }}
+          TAURI_SIGNING_PRIVATE_KEY_PASSWORD: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY_PASSWORD }}
+        run: |
+          set -euo pipefail
+          umask 077
+          KEY_FILE="$RUNNER_TEMP/updater.key"
+          printf '%s' "$TAURI_SIGNING_PRIVATE_KEY" > "$KEY_FILE"
+          chmod 600 "$KEY_FILE"
+          export CAPTAE_UPDATER_KEY="$KEY_FILE"
+          TAG='${{ inputs.tag }}'
+          VER="${TAG#v}"
+          [ -n "$VER" ] || VER="$(python3 -I -c \"import json; print(json.load(open('apps/desktop/src-tauri/tauri.conf.json'))['version'])\")"
+          for f in target/release/bundle/deb/*.deb target/release/bundle/appimage/*.AppImage; do
+            scripts/sign-update.sh "$f" "$VER"
+          done
+          rm -f "$KEY_FILE"
@@
       - uses: actions/upload-artifact@v4
         with:
           name: nexusvl-linux
           path: |
             target/release/bundle/deb/*.deb
             target/release/bundle/appimage/*.AppImage
+            target/release/bundle/deb/*.deb.sig
+            target/release/bundle/appimage/*.AppImage.sig
           if-no-files-found: error
@@
       - name: 挂到 Release
         if: inputs.upload && inputs.tag != ''
         env:
           GH_TOKEN: ${{ github.token }}
-        run: gh release upload "${{ inputs.tag }}" target/release/bundle/deb/*.deb target/release/bundle/appimage/*.AppImage --clobber
+        run: gh release upload "${{ inputs.tag }}" target/release/bundle/deb/*.deb target/release/bundle/deb/*.deb.sig target/release/bundle/appimage/*.AppImage target/release/bundle/appimage/*.AppImage.sig --clobber
+
+  publish-updater-metadata:
+    if: inputs.upload && inputs.tag != ''
+    needs: [windows, linux]
+    runs-on: ubuntu-22.04
+    environment: release
+    steps:
+      - uses: actions/checkout@v4
+        with:
+          ref: ${{ inputs.tag || github.ref }}
+      - name: Download signed updater assets from draft release
+        env:
+          GH_TOKEN: ${{ github.token }}
+        run: |
+          set -euo pipefail
+          TAG='${{ inputs.tag }}'
+          VER="${TAG#v}"
+          DIR="target/release/updater-$VER"
+          mkdir -p "$DIR"
+          gh release download "$TAG" --repo "$GITHUB_REPOSITORY" --dir "$DIR" --clobber \
+            --pattern "NexusVL_${VER}_x64-setup.exe" \
+            --pattern "NexusVL_${VER}_x64-setup.exe.sig" \
+            --pattern "NexusVL_${VER}_amd64.deb" \
+            --pattern "NexusVL_${VER}_amd64.deb.sig" \
+            --pattern "NexusVL_${VER}_amd64.AppImage" \
+            --pattern "NexusVL_${VER}_amd64.AppImage.sig" \
+            --pattern "NexusVL_${VER}_aarch64.app.tar.gz" \
+            --pattern "NexusVL_${VER}_aarch64.app.tar.gz.sig"
+      - name: Validate signatures against pubkey
+        run: |
+          set -euo pipefail
+          TAG='${{ inputs.tag }}'; VER="${TAG#v}"; DIR="target/release/updater-$VER"
+          for f in "$DIR"/NexusVL_*; do
+            case "$f" in *.sig) continue ;; esac
+            python3 -I scripts/check-update-sig.py "$f" "$VER" apps/desktop/src-tauri/tauri.conf.json
+          done
+      - name: Generate latest.json
+        run: |
+          set -euo pipefail
+          TAG='${{ inputs.tag }}'; VER="${TAG#v}"; DIR="target/release/updater-$VER"
+          python3 -I - "$DIR" "$VER" "$TAG" "$GITHUB_REPOSITORY" <<'PY'
+          import datetime,json,os,sys
+          d,ver,tag,repo=sys.argv[1:]
+          base=f"https://github.com/{repo}/releases/download/{tag}"
+          plats={
+            "darwin-aarch64-app": f"NexusVL_{ver}_aarch64.app.tar.gz",
+            "windows-x86_64-nsis": f"NexusVL_{ver}_x64-setup.exe",
+            "linux-x86_64-appimage": f"NexusVL_{ver}_amd64.AppImage",
+            "linux-x86_64-deb": f"NexusVL_{ver}_amd64.deb",
+          }
+          out={"version":ver,"notes":f"NexusVL {ver}: https://github.com/{repo}/releases/tag/{tag}","pub_date":datetime.datetime.now(datetime.timezone.utc).replace(microsecond=0).isoformat().replace('+00:00','Z'),"platforms":{}}
+          for k,name in plats.items():
+            sig=open(os.path.join(d,name+'.sig'),encoding='utf-8').read().strip()
+            if not sig: raise SystemExit(f'empty sig: {name}')
+            out['platforms'][k]={"url":f"{base}/{name}","signature":sig}
+          assert sorted(out['platforms'])==sorted(plats)
+          json.dump(out,open(os.path.join(d,'latest.json'),'w',encoding='utf-8'),ensure_ascii=False,indent=2)
+          print('latest.json OK',sorted(out['platforms']))
+          PY
+      - name: Upload latest.json to draft release
+        env:
+          GH_TOKEN: ${{ github.token }}
+        run: gh release upload "${{ inputs.tag }}" "target/release/updater-${{ inputs.tag }}"/*.json --repo "$GITHUB_REPOSITORY" --clobber
+      - name: Rebuild SHA256SUMS.txt
+        env:
+          GH_TOKEN: ${{ github.token }}
+        run: |
+          set -euo pipefail
+          TAG='${{ inputs.tag }}'; VER="${TAG#v}"; DIR="target/release/updater-$VER/all"
+          mkdir -p "$DIR"
+          gh release download "$TAG" --repo "$GITHUB_REPOSITORY" --dir "$DIR" --clobber
+          rm -f "$DIR/SHA256SUMS.txt"
+          (cd "$DIR" && sha256sum -- * > "../SHA256SUMS.txt")
+          gh release upload "$TAG" --repo "$GITHUB_REPOSITORY" --clobber "target/release/updater-$VER/SHA256SUMS.txt"
```

**Notes for winlinux diff:**
- `publish-updater-metadata` assumes macOS workflow already uploaded `NexusVL_<ver>_aarch64.app.tar.gz` and `.sig` to the same draft release. If not present, job fails loudly — this is intentional. Document release order.
- Job should also assert release is draft before uploading `latest.json` to avoid accidental live publish. Add: `draft=$(gh release view "$TAG" --json isDraft --jq .isDraft); test "$draft" = true`.
- Windows code signing step is a placeholder: owner specified **free OV/EV, not Azure Artifact Signing**. Pick provider and wire its CLI/action; sign before SHA256 and before updater signing.
- Consider moving updater signing to a dedicated script `scripts/ci-sign-updater-artifacts.sh` to avoid YAML duplication and quoting bugs.
- `tauri.conf.json` version must match tag; keep the existing guard.

## Verification / guardrails checklist

- [ ] `TAURI_SIGNING_PRIVATE_KEY` + `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` in `release` environment secrets only.
- [ ] `tauri.conf.json` `plugins.updater.pubkey` matches the private key. Smoke: sign temp file, `check-update-sig.py` PASS.
- [ ] `release-macos.yml` produces signed+notarized DMG and signed `app.tar.gz`+`.sig`.
- [ ] `release-winlinux.yml` produces signed Windows installer (free OV/EV, not Azure Artifact Signing), signed updater `.sig` for exe/deb/AppImage.
- [ ] `latest.json` has all 4 keys: `darwin-aarch64-app`, `windows-x86_64-nsis`, `linux-x86_64-appimage`, `linux-x86_64-deb`.
- [ ] `latest.json` uploaded only to draft release; publish is manual after smoke test.
- [ ] `SHA256SUMS.txt` regenerated after latest.json/sig upload.
- [ ] Post-publish: `GET /releases/latest/download/latest.json` returns 200, JSON valid, old client sees update.
- [ ] DESIGN §15 updated to reflect CI-secret policy + guardrails (separate docs task).

## Risks / open decisions

1. **Windows OV/EV provider integration.** Free OV/EV is specified; exact provider/tooling not selected in repo. Avoid Azure Artifact Signing. Need provider-specific secrets and signing command; some providers require hardware token/agent or specific runner.
2. **mac runner model.** Self-hosted runner with Keychain identity is simplest; GitHub-hosted needs ephemeral keychain import and careful secret handling.
3. **Cross-workflow coordination.** `publish-updater-metadata` depends on mac assets being in release. If mac workflow fails/late, metadata job fails. Orchestrator workflow would remove this.
4. **Key rotation.** Existing installed clients trust current pubkey. Rotating key requires app update carrying new pubkey; old clients won't accept signatures from new key.
5. **Draft-release guard removal.** Current `release-sign-updates.sh` refuses non-draft; CI metadata job should keep equivalent guard.
6. **createUpdaterArtifacts.** Not enabled in tauri.conf. Not required if signing post-build with `sign-update.sh`; enabling it could simplify but changes build outputs. Recommend explicit post-build signing first.

## Bottom line

- **Secrets:** move updater signing to `release` environment secrets: `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; add mac signing/notary secrets per runner model; add Windows free OV/EV provider secrets (not Azure Artifact Signing).
- **Keypair:** generate with `cargo tauri signer generate -w keys/updater.key`; private key+password -> CI secrets; public key must match `tauri.conf.json plugins.updater.pubkey`. Rotating key is a trust migration event.
- **Workflow shape:** macOS workflow signs/notarizes DMG and produces signed `app.tar.gz`+`.sig`; win/linux workflow signs installers/artifacts and produces `.sig` files; a metadata job assembles 4-platform `latest.json` only for draft releases and regenerates `SHA256SUMS.txt`.
- **Main caution:** this is a deliberate DESIGN §15 policy change. Apply only with protected environment, required reviewers, no-log secret handling, and draft-release guard.