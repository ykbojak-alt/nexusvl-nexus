# Third-Party Notices

NexusVL code is licensed under AGPL-3.0-or-later, see `LICENSE`. Install packages also include third-party components, each under its original license.
License texts, copyright lines, and source locations are in `licenses/`. In packages: macOS `NexusVL.app/Contents/Resources/`, Windows install dir (default `%LOCALAPPDATA%\NexusVL`), Linux `/usr/lib/NexusVL/` (AppImage `usr/lib/NexusVL/`); `licenses/` and this notice are there.

## 1. Standalone programs bundled with install packages

NexusVL invokes them as subprocesses (CLI args, reads output) and does not link their code. Versions are the same across platforms; build sources are in "Build" column and `SOURCE.md` in detail dirs.

| Program | Version | License | Build | Source | Details |
|---|---|---|---|---|---|
| yt-dlp (official PyInstaller dir build) | 2026.10.26 | Source Unlicense; official bundled file includes Python/other components, distributed overall as GPL-3.0-or-later | Official `yt-dlp_macos.zip`, `yt-dlp_win.zip`, `yt-dlp_linux.zip` | https://github.com/yt-dlp/yt-dlp | `licenses/yt-dlp/` |
| FFmpeg / ffprobe (static build) | 9.0.2 | GPL-3.0-or-later (`--enable-gpl --enable-version3`, includes libass, x264, x265, etc.) | macOS: martin-riedl.de arm64 build; Windows/Linux: BtbN/FFmpeg-Builds GPL build (n9.0.2-39-g7adfbe40dc) | https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz | `licenses/ffmpeg/` |
| aria2 | 1.37.0 | GPL-2.0-or-later with OpenSSL exception; macOS/Linux builds linked with OpenSSL 3 (Apache-2.0) distributed as GPL-3.0-or-later; bundled libs have their own licenses in details | macOS: Homebrew build with OpenSSL, libssh2, c-ares, SQLite, libintl dynamic libs; Windows: official build (static GMP, Expat, SQLite, zlib, c-ares, libssh2); Linux: `scripts/fetch-sidecars-linux.sh` builds from source (static OpenSSL 3.5, c-ares, zlib, Expat, SQLite) | https://github.com/aria2/aria2 | `licenses/aria2/` |
| deno (used by yt-dlp for YouTube JS challenge) | 2.9.8 | MIT | Official binary | https://github.com/denoland/deno | `licenses/deno/` |
| WanGP (wgp.py) - local generative media server | 1.30.0+ | WanGP Community License 2.0 (UI/documentation credit required) | User installs separately (Python venv + wgp.py) and points Settings -> WanGP -> "WAN2 folder" at that directory | https://github.com/deepbeepmeep/WanGP | Not bundled: installed by the user, license text in that repository's `LICENSE.txt` |
| Capptivo (screen recorder, optional sidecar) | 1.0.4 | MIT | User installs separately (official release from https://github.com/SECHAK-AG/capptivo) and points Settings -> Recording at the binary, or places `capptivo`/`capptivo.exe` on PATH; env override `NEXUSVL_RECORDER_BIN` | https://github.com/SECHAK-AG/capptivo | Not bundled: installed by the user, license text in that repository's `LICENSE.txt` |

GPL program source acquisition and written offer: see `licenses/README.md`.

### WanGP notice (required when integrated)

This product integrates WanGP for local generative media. WanGP is available at https://github.com/deepbeepmeep/WanGP; install it separately and point Settings -> WanGP -> "WAN2 folder" at it. See its LICENSE.txt for terms.

### Capptivo notice (required when integrated)

This product can integrate Capptivo for local screen recording. Capptivo is available at https://github.com/SECHAK-AG/capptivo; install it separately and point Settings -> Recording at the binary (or put `capptivo` on PATH). See its `LICENSE.txt` for terms (MIT).

Privacy note: the Capptivo sidecar is an independent app — when the user runs it, it may perform its own network activity (update checks, model downloads). NexusVL does not bundle or proxy that traffic; the disclosure is shown in Settings -> Recording.

### Capptivo-derived recorder module (MIT)

Parts of the native screen-recorder module in `crates/nexusvl-recorder`
(capture backends, encoder/session pipeline, project model) are derived from
**Capptivo** (https://github.com/SECHAK-AG/capptivo), Copyright its authors,
licensed under the MIT License. Derived files carry a Capptivo attribution
header; the MIT license text is in that repository's `LICENSE.txt`.
NexusVL incorporates this code into an AGPL-3.0-or-later project, which the
MIT License permits. Once the native module ships, the Capptivo sidecar is no
longer required.

The Linux capture backend (`crates/nexusvl-recorder/src/backend/linux/`,
W-L1) is derived from **ObsLite** (https://github.com/25Dark25/ObsLite),
Copyright its authors, licensed under the MIT License. Derived files carry an
ObsLite attribution header; the MIT license text is in that repository's
`LICENSE.txt`.

## 2. Bundled into NexusVL app and browser extension

| Component | License | Copyright | Used in | Details |
|---|---|---|---|---|
| React, React DOM 19.3.1, scheduler 0.28.0 | MIT | Meta Platforms, Inc. and affiliates | Desktop UI, extension toolbar panel | `licenses/npm-packages.md` |
| Motion 14.14 (motion, framer-motion, motion-dom, motion-utils) | MIT | Framer B.V., Motion B.V. | Motion/animation | same |
| Sonner 2.0.8 | MIT | Emil Kowalski | Toasts | same |
| @tauri-apps/api 2.11.1 | MIT or Apache-2.0 (used under MIT) | Tauri Apps Contributors | UI/Rust backend communication | same |
| tslib 2.9.1 | 0BSD | Microsoft Corporation | Brought in by Motion | same |
| Hugeicons Free (@hugeicons/core-free-icons 4.4.0, @hugeicons/react 1.1.10) | MIT | 2025 Hugeicons | Icons (UI, extension web components `extension/lib/kit.js`, embedded in affectUI components with attribution comments) | `licenses/hugeicons/LICENSE.md` |
| affectUI free components (36, source https://www.affectui.com, copied into `apps/desktop/src/components/ui/`) | MIT (as stated on website; MIT text attached) | affectUI | Buttons, menus, dialogs, forms, segmented controls, tooltips, etc. | `licenses/affectui/LICENSE.md` |
| Geist, Geist Mono fonts | SIL Open Font License 1.1 | 2024 The Geist Project Authors | Desktop, extension | `licenses/geist/OFL.txt` |
| Open movie stills: *Big Buck Bunny*, *Sintel*, *Tears of Steel*, *Elephants Dream* | CC BY 3.0 (*Elephants Dream* CC BY 2.5) | Blender Foundation (*Elephants Dream* also Netherlands Media Art Institute) | Onboarding illustrations, installer window background (original, cropped for cards) | `licenses/blender-stills/README.md` |
| Site icons (YouTube, Bilibili, Douyin/TikTok, X, Instagram) | CC0 1.0 (Simple Icons); marks owned by respective owners | - | Source site references | `apps/desktop/src/assets/img/CREDITS.md` |
| Tauri 2.11 and other Rust dependencies (all platforms in one table, platform-specific notes: Windows windows-sys/webview2-com, Linux gtk/webkit2gtk bindings, etc.) | mostly MIT / Apache-2.0; also BSD-3-Clause, ISC, Zlib, MPL-2.0 (cssparser, selectors, dtoa-short, option-ext, unmodified), Unicode-3.0, CDLA-Permissive-2.0, etc. | see list | Desktop and CLI `nexusvl` | `licenses/rust-crates.md` |

`licenses/npm-packages.md`, `licenses/rust-crates.md` are generated offline by `scripts/gen-licenses.py`.

<!-- DRAFT (W-LICENSES-E3-PREP) — DO NOT ENABLE until E3 wgpu/glyphon feature ships in a release build.
     While the `wgpu` feature is off (current state), these crates are NOT bundled and must NOT
     appear in the live table above. When E3 turns the feature on: run scripts/gen-licenses.py,
     then move the rows below into the table above (delete this comment).
     E3B-N3 audit (2026-12, DEVIN): `cargo tree -p nexusvl-editor-engine --features wgpu,glyphon`
     vs default features → 85 additional crates, all permissive: MIT / Apache-2.0 / Zlib /
     BSD-2-Clause / ISC. Notables: self_cell 1.3.0 is "Apache-2.0 OR GPL-2.0-only" — usable under
     Apache-2.0 (no GPL obligation); codespan-reporting/unicode-linebreak Apache-2.0;
     spirv Apache-2.0; zerocopy BSD-2-Clause OR Apache-2.0 OR MIT. No LGPL/AGPL-only crates.
     License texts still need the gen-licenses.py regen at release packaging. -->
<!--
| wgpu 30.0.2 (+ wgpu-core/hal/types, naga 30, ash, glow, gpu-allocator, khronos-egl, raw-window-handle) | MIT OR Apache-2.0 | wgpu contributors / gfx-rs | Editor GPU overlay (E3) | `licenses/rust-crates.md` (after regen) |
| glyphon 0.12.0 (+ cosmic-text 0.19, swash 0.2.10, fontdb 0.23, self_cell 1.3, unicode-*) | MIT OR Apache-2.0 OR Zlib (self_cell: Apache-2.0 OR GPL-2.0-only, used under Apache-2.0) | glyphon/cosmic-text authors | Editor text/captions (E3) | `licenses/rust-crates.md` (after regen) |
| pollster 0.4.0 | Apache-2.0/MIT | zesterer | wgpu init (E3) | same |
| bytemuck 1.25.2 (+ bytemuck_derive) | Zlib OR Apache-2.0 OR MIT | Lokathor | wgpu buffers (E3) | same |
-->

## 3. System libraries bundled in Linux AppImage

AppImage bundles some system libraries from build machine (Ubuntu 22.04) so it can run across distros: GTK 3, WebKitGTK 4.1 and dependencies. These are dynamically linked, unmodified, mostly LGPL-2.1-or-later; others MIT/BSD permissive. List/licenses/source (Ubuntu source packages) in `licenses/linux-appimage-libs.md`. `.deb` does not bundle these; it uses system libs. Windows uses system WebView2 (installer downloads from Microsoft if missing), not bundled.

## 4. Downloaded on demand (not in install package)

| Component | License | When downloaded |
|---|---|---|
| faster-whisper, CTranslate2 and Python deps | MIT etc. | When user clicks "Install speech recognition" in settings/onboarding; installed into separate Python env in data dir from PyPI |
| Whisper models (faster-whisper converted) | MIT | Same as above, downloaded from Hugging Face |
| New yt-dlp | same as section 1 | Auto-update: downloaded from GitHub official releases, verified with bundled yt-dlp official public key signature and SHA256 before replace |

## 5. Development/demo only (not in install package)

TypeScript, Vite, @vitejs/plugin-react, @types/react, @types/react-dom, vite-plugin-singlefile (demo build single HTML) are dev dependencies; demo backend stills in `apps/desktop/src/dev/img/` (CC BY, see `CREDITS.md` there). Not included in official install packages.

## 6. Mobile

Rust core compiled into mobile apps (`crates/nexusvl-mobile`) crate list: `licenses/rust-crates-mobile.md` (generated).

### Android full edition download engine (`apps/android/engine`)

Only in Android full edition APK (F-Droid, GitHub Releases), not in iOS/desktop. Standalone programs/libs; NexusVL invokes yt-dlp, ffmpeg, ffprobe, qjs as subprocesses, does not link them; files renamed to `lib*.so` in native lib dir only because Android 10+ allows execution there. Build/package scripts in `scripts/mobile/android-engine/`.

| Component | Version | License | Source | Details |
|---|---|---|---|---|
| Python (python.org official Android embedded package, as-is) | 3.14.10 | PSF License; bundled OpenSSL 3.5.9 is Apache-2.0, SQLite public domain, bzip2/xz/zstd/libffi BSD/0BSD/MIT | https://www.python.org/downloads/release/python-31410/ | `licenses/python/` |
| yt-dlp (official zipapp, pure Python) | 2026.11.23 | Unlicense (bundled meriyah ISC, astring MIT, license text kept in file) | https://github.com/yt-dlp/yt-dlp/releases/tag/2026.11.23 | `licenses/yt-dlp-android/` |
| QuickJS (built from source, unmodified) | 2026-06-04 | MIT | https://bellard.org/quickjs/ | `licenses/quickjs/` |
| FFmpeg / ffprobe (LGPL build from source, unmodified, no GPL components) | 9.1 | LGPL-3.0-or-later (`--enable-version3`: linked with Apache-2.0 OpenSSL 3, Apache-2.0 compatible only with LGPL 3.0) | https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz | `licenses/ffmpeg-android/` (source acquisition, build scripts, written offer) |
| LAME (MP3 encoder, statically linked into FFmpeg libavcodec) | 3.100 | LGPL-2.0-or-later | https://lame.sourceforge.io | `licenses/ffmpeg-android/` |
| dav1d (AV1 decoder, statically linked into FFmpeg libavcodec) | 1.5.5 | BSD-2-Clause | https://code.videolan.org/videolan/dav1d | `licenses/ffmpeg-android/` |

yt-dlp can be updated in-app: download new zipapp from GitHub official releases, verify with yt-dlp official public key signature and SHA256, self-check before replacing (license same as above).