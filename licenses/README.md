# Third-party licenses and source locations

This directory is copied into install packages as-is: macOS in `NexusVL.app/Contents/Resources/licenses/`, Windows in install dir (default `%LOCALAPPDATA%\NexusVL`) `licenses\`, Linux in `/usr/lib/NexusVL/licenses/` (in AppImage `usr/lib/NexusVL/licenses/`). Overview: repository root `THIRD_PARTY_NOTICES.md`.

## Standalone programs bundled with install packages

These programs are distributed as **standalone executables**. NexusVL calls them as subprocesses (CLI args, reads output) and does not link their code. Each keeps its own license; license texts and source acquisition details are in corresponding subdirectories (`SOURCE.md` describes build per platform).

| Program | Version | License | Builds by platform | Directory |
|---|---|---|---|---|
| FFmpeg / ffprobe | 9.0.2 | GPL-3.0-or-later (GPL components enabled, includes libass) | macOS: martin-riedl.de static build; Windows/Linux: BtbN/FFmpeg-Builds GPL static build | `ffmpeg/` |
| aria2 | 1.37.0 | GPL-2.0-or-later (with OpenSSL exception); macOS/Linux builds linked with OpenSSL 3 distributed as GPL-3.0-or-later | macOS: Homebrew build with OpenSSL, libssh2, c-ares, SQLite, libintl dynamic libs; Windows: official build (static GMP, Expat, SQLite, zlib, c-ares, libssh2); Linux: built from source by repo script (static OpenSSL, c-ares, zlib, Expat, SQLite) | `aria2/` |
| yt-dlp | 2026.10.26 | Source Unlicense; official bundled dir includes GPL-3.0-or-later components | Official `yt-dlp_macos.zip`, `yt-dlp_win.zip`, `yt-dlp_linux.zip` | `yt-dlp/` |
| deno | 2.9.8 | MIT | Official binary | `deno/` |

Source: GitHub Release page for each version (https://github.com/ykbojak-alt/nexusvl-nexus/releases) includes corresponding source archives for FFmpeg, aria2, yt-dlp; FFmpeg statically linked library source URLs are in `ffmpeg/SOURCE.md` build scripts.

Written offer: for three years from this release, anyone may request complete corresponding source code for the GPL programs above (including FFmpeg statically linked libraries) via project GitHub Issues; we will provide it free of charge (or provide archived copies of source package URLs listed in subdirectories).

## Bundled into NexusVL app and extension

| What | License | File |
|---|---|---|
| affectUI free components (36, source in `apps/desktop/src/components/ui/`) | MIT | `affectui/LICENSE.md` |
| Hugeicons Free icons (UI, extension web components, embedded in affectUI components) | MIT | `hugeicons/LICENSE.md` |
| Geist, Geist Mono fonts (desktop, extension) | SIL Open Font License 1.1 | `geist/OFL.txt` |
| Blender open movie stills used in onboarding and installer window | CC BY 3.0 / CC BY 2.5 | `blender-stills/README.md` |
| npm dependencies (React, Motion, Sonner, @tauri-apps/api... 12 packages) | MIT, 0BSD | `npm-packages.md` |
| Rust dependencies (Tauri and other crates, all platforms in one table with platform notes) | mostly MIT / Apache-2.0; also BSD, ISC, Zlib, MPL-2.0, Unicode-3.0, CDLA-Permissive-2.0, etc. | `rust-crates.md` |

`npm-packages.md` and `rust-crates.md` are generated offline by `scripts/gen-licenses.py` (reads `cargo tree`, `cargo metadata`, `package-lock.json`); rerun after dependency changes.

### Planned dependencies (editor/export engine — not yet in `Cargo.toml`)

The editor/export engine epic (`docs/ROADMAP-EDITOR.md`, specs `docs/recorder/ARCH-wrec*e*spec.md`) will add a GPU stack in phases E3–E5. These crates are **not yet dependencies**, so `gen-licenses.py` cannot list them until they land in `Cargo.toml` — at that point rerun it and add the real version/notice rows above.

| Planned crate | Phase | Expected license | Note |
|---|---|---|---|
| `wgpu` (v30+) | E3 | MIT OR Apache-2.0 | GPU compositor (Metal/DX12/Vulkan/GL) |
| `glyphon` (0.12, + transitive `cosmic-text`/`swash`) | E3 | MIT OR Apache-2.0 / Zlib | text/captions rendering — verify exact terms when added |
| GPU-surface integration (raw-window-handle / winit-class, exact crate TBD in E4) | E4 | TBD | native child-window surface for live preview |
| `png` (thumbnails) | E5 | MIT / Apache-2.0 | export thumbnails |

This note is informational (planning); it is **not** a substitute for the generated rows — regenerate `licenses/` in the phase that introduces each crate.

**Status (2026-12-02):** E3 implementation is in progress (architecture/impl spec ready,
`ARCH-wede3implspec.md`; prep/version recommendations in `ARCH-wede3prep.md`), but **no
GPU crates are dependencies yet** — `crates/nexusvl-editor-engine/Cargo.toml` only carries
empty reserved feature flags (`wgpu = []`, `glyphon = []`) and `Cargo.lock` has none of
`wgpu`/`glyphon`/`naga`/`cosmic-text`/`swash`. So `gen-licenses.py` still cannot list
them, and `THIRD_PARTY_NOTICES.md` intentionally has no wgpu/glyphon rows yet. When DEVIN
adds the actual deps for E3, run `python3 scripts/gen-licenses.py`, confirm the real
version rows land in `licenses/rust-crates.md`, and add matching attribution to
`THIRD_PARTY_NOTICES.md`. Pin a single wgpu major across the workspace and a compatible
glyphon (per `ARCH-wede3prep` §2) before regen.

## Android full edition download engine

Only in Android full edition APK (see `THIRD_PARTY_NOTICES.md` section 5):

| Program | Version | License | Directory |
|---|---|---|---|
| Python (official Android embedded package, includes OpenSSL, SQLite, etc.) | 3.14.10 | PSF License; OpenSSL is Apache-2.0 | `python/` |
| yt-dlp (official zipapp) | 2026.11.23 | Unlicense | `yt-dlp-android/` |
| QuickJS | 2026-06-04 | MIT | `quickjs/` |
| FFmpeg / ffprobe (LGPL build, linked with LAME 3.100, dav1d 1.5.5) | 9.1 | LGPL-3.0-or-later (linked with OpenSSL 3); LAME is LGPL-2.0-or-later, dav1d is BSD-2-Clause. Source/build method in `SOURCE.md` | `ffmpeg-android/` |

## Mobile app third-party libraries

| What | License | File |
|---|---|---|
| Android app Maven dependencies (Jetpack Compose, CameraX, ZXing core, JNA, backdrop, rustls-platform-verifier Kotlin part...) | mostly Apache-2.0; JNA used under Apache-2.0; CameraX core also includes BSD-licensed libyuv | `android-libraries.md` (generated) |
| Mobile Rust core (iOS, Android shared) | see file | `rust-crates-mobile.md` |
| iOS app | no third-party Swift packages, system frameworks only | - |

## System libraries bundled in Linux AppImage

AppImage bundles some system libraries NexusVL uses (copied from Ubuntu 22.04 build machine) into `usr/lib/`: GTK 3, WebKitGTK 4.1 and dependencies like GLib, libsoup, HarfBuzz, etc. These are dynamically linked and unmodified, mostly LGPL-2.1-or-later (GTK, GLib, WebKitGTK, libsoup, etc.), others MIT/BSD/ISC permissive; list/licenses/source acquisition in `linux-appimage-libs.md`. `.deb` does not bundle these; it uses system libraries.