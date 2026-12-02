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

### GPU stack (editor/export engine E3–E5) — declared, off by default

The editor/export engine epic (`docs/ROADMAP-EDITOR.md`, specs `docs/recorder/ARCH-wrec*e*spec.md`) adds a GPU stack in phases E3–E5. As of W-LICENSES-E3-PREP the E3 crates are **already declared `optional` in `crates/nexusvl-editor-engine/Cargo.toml`** (see Status below), but **off by default**, so `gen-licenses.py` does not list them until the feature is enabled in a shipped build.

| Planned crate | Phase | Expected license | Note |
|---|---|---|---|
| `wgpu` (v30+) | E3 | MIT OR Apache-2.0 | GPU compositor (Metal/DX12/Vulkan/GL) |
| `glyphon` (0.12, + transitive `cosmic-text`/`swash`) | E3 | MIT OR Apache-2.0 / Zlib | text/captions rendering — verify exact terms when added |
| GPU-surface integration (raw-window-handle / winit-class, exact crate TBD in E4) | E4 | TBD | native child-window surface for live preview |
| `png` (thumbnails) | E5 | MIT / Apache-2.0 | export thumbnails |

This note is informational (planning); it is **not** a substitute for the generated rows — regenerate `licenses/` in the phase that introduces each crate.

**Status (2026-12-02, W-LICENSES-E3-PREP):** the GPU deps are now **declared in
`crates/nexusvl-editor-engine/Cargo.toml`** as **optional, off-by-default** — `wgpu = 30`
(features `dep:wgpu,pollster,bytemuck`), `glyphon = 0.12` (depends on `wgpu`), `pollster
= 0.4`, `bytemuck = 1`, all `optional = true`. Consequences that matter for licensing:

- They **resolve** in `Cargo.lock` (wgpu 30.0.2, glyphon 0.12.0, cosmic-text 0.19, swash
  0.2.10, fontdb 0.23, naga 30.0.2, …), but they are **not compiled into the release
  build** while the `wgpu` feature is off (`nexusvl-desktop` depends on editor-engine
  without enabling it → `cargo tree -p nexusvl-desktop` shows **0** wgpu/glyphon crates).
- So `gen-licenses.py` (which reads `cargo tree -e normal` per target) lists **none** of
  them in `licenses/rust-crates.md` — which is **correct**: not bundled yet. Do **not**
  hand-add wgpu/glyphon rows to `THIRD_PARTY_NOTICES.md` until the feature is actually
  enabled in a shipped build.
- **When E3 ships with `wgpu` on** (default feature or desktop feature wiring): run
  `python3 scripts/gen-licenses.py`, confirm the rows land, add matching attribution to
  `THIRD_PARTY_NOTICES.md` §2. Enabling the feature adds **≈80 crates** (editor-engine normal
  tree 47 → 127; measured `2026-12`, `cargo tree -p nexusvl-editor-engine [--features
  wgpu,glyphon]`). All are permissive — see the copyleft note below. **Full step-by-step:
  [`docs/Licenses-E3B-ENABLE.md`](../docs/Licenses-E3B-ENABLE.md) runbook.**

**Copyleft check for the GPU stack (AGPL project, static Rust linking):** the wgpu +
glyphon subtree (163 crates) contains **no GPL-only, LGPL-only or MPL/EPL/CDDL** crates.
The only GPL-tagged entry is `self_cell 1.3.0` = **"Apache-2.0 OR GPL-2.0-only"** — a
dual license, so we take **Apache-2.0** and the GPL branch imposes nothing. Everything
else is MIT / Apache-2.0 / Zlib / ISC / BSD-2-Clause / Unicode-3.0 / Unlicense. Why this
matters: NexusVL is **AGPL-3.0-or-later** and Rust links statically, so a **GPL-only**
dependency would make the combined binary GPL-2.0/3.0-only and conflict with AGPL
(AGPL is *not* compatible with GPL-2.0-only downstream; AGPL §13 + GPLv3 §13 both push
source disclosure, but the two licenses can't simply be combined). Dual/OR-licensed
crates are fine because we elect the permissive arm. **Rule for future crate additions to
E3/E4:** reject any crate whose only option is GPL/LGPL/AGPL/SSPL; accept MIT/Apache/BSD/
Zlib/ISC/Unicode and dual-licensed "permissive OR copyleft" (pick permissive). The
`gen-licenses.py` table already flags the license expression per crate — scan for a bare
`GPL`, `LGPL`, `SSPL` before merging. (MPL-2.0 is file-level copyleft and currently appears
only in Tauri's `cssparser`/`selectors` and mobile-only `uniffi`; MPL-2.0 files are
unmodified and MPL-2.0 §3.3 permits larger work under other terms — acceptable, no
action.)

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