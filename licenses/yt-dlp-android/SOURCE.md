# yt-dlp 2026.11.23 (Android full edition)

Android full edition bundles the official yt-dlp **zipapp** (release file named `yt-dlp`, pure Python source packed as zip), run by the APK's Python interpreter. It is not a PyInstaller executable and does not include GPL components.

- License: Unlicense, full text in `LICENSE.Unlicense`
- Source: https://github.com/yt-dlp/yt-dlp/releases/tag/2026.11.23
  - `yt-dlp`, SHA256 `e8665ed64d6b9172773e812f891fb707a0cb1ee8d9ef4fc1acb00cabee4c5256`
  - Verification: verify `SHA2-256SUMS.sig` with yt-dlp official public key (Simon Sawicki, yt-dlp signing key, fingerprint `AC0CBBE6848D6A873464AF4E57CF65933B5A7581`, `crates/nexusvl-core/assets/yt-dlp-public.key`), then check SHA256 from manifest
- Bundled yt-dlp-ejs 0.8.0 (YouTube JS challenge scripts, Unlicense) packages meriyah 6.1.4 (ISC) and astring 1.9.0 (MIT); their license texts are kept at top of script file (`yt_dlp_ejs/yt/solver/lib.min.js`) unchanged
- No modifications. App may update yt-dlp in-app (F-Droid allowed): same official signature and SHA256 verification, self-check before replacement, see `work/mobile/M3-android-engine.md`
