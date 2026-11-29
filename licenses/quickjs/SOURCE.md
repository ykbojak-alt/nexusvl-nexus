# QuickJS 2026-06-04 (Android full edition)

yt-dlp needs a JS runtime for YouTube JS challenge. Android full edition bundles a QuickJS CLI `qjs` built from source (named `libqjs.so` in APK). Only in Android full edition.

- Authors: Fabrice Bellard, Charlie Gordon
- License: MIT, full text in `LICENSE` (original from source package)
- Source: https://bellard.org/quickjs/quickjs-2026-06-04.tar.xz , SHA256 `b376e839b322978313d929fd20663b11ba58b75df5a46c126dd19ea2fa70ad2a`
- No source modifications. Build method: `scripts/mobile/android-engine/build-quickjs.sh` (Android NDK 28.2.13676358, `-O2`, API 26)
