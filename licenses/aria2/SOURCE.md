# aria2 1.37.0

- License: GPL-2.0-or-later with OpenSSL exception; GPLv2 full text in `COPYING.GPLv2`, exception and old OpenSSL license text it references in `LICENSE.OpenSSL`.
  That exception targets old OpenSSL license; OpenSSL 3 changed to Apache-2.0 (incompatible with GPLv2, compatible with GPLv3),
  so builds linked with OpenSSL 3 (macOS, Linux) are distributed as **GPL-3.0-or-later** under "or later version"; GPLv3 full text in `../ffmpeg/COPYING.GPLv3`. Windows build does not use OpenSSL (TLS uses Windows SChannel), distributed as GPL-2.0-or-later.
- Upstream source: https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0.tar.xz
  (SHA256 `60a420ad7085eb616cb6e2bdf0a7206d68ff3d37fb5a956dc44242eb2f79b66b`)
- License texts for statically linked or bundled libs in `libs/` (copyright years by latest versions, terms same). SQLite is public domain, no license text.
- libstdc++, libgcc covered by GCC Runtime Library Exception, no additional obligations.

## macOS (arm64)

`NexusVL.app/Contents/MacOS/aria2c`, from Homebrew aria2 1.37.0 build; its dependent dynamic libs bundled in
`Contents/Resources/aria2-libs/` (OpenSSL legacy module loaded by aria2 at startup in `ossl-modules/`), prepared by `scripts/fetch-sidecars.sh`:

| Library | Version | License | Source |
|---|---|---|---|
| OpenSSL (libssl, libcrypto, legacy module) | 3.6.4 | Apache-2.0 (`libs/OpenSSL-3-LICENSE.txt`) | https://github.com/openssl/openssl/releases/tag/openssl-3.6.4 |
| libssh2 | 1.11.1 | BSD-3-Clause (`libs/libssh2-COPYING.txt`) | https://libssh2.org/download/libssh2-1.11.1.tar.gz |
| c-ares | 1.34.6 | MIT (`libs/c-ares-LICENSE.md`) | https://github.com/c-ares/c-ares/releases/tag/v1.34.6 |
| SQLite | 3.53.2 | Public domain | https://www.sqlite.org/ |
| GNU gettext (libintl) | 1.0 | LGPL-2.1-or-later | https://ftpmirror.gnu.org/gettext/gettext-1.0.tar.gz |

libintl is provided as a separate dynamic library and can be replaced by a user-built version (LGPL requirement).

## Windows (x64)

Install dir `aria2c.exe`: aria2 official release `aria2-1.37.0-win-64bit-build1.zip`
(https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0-win-64bit-build1.zip ,
SHA256 `67d015301eef0b612191212d564c5bb0a14b5b9c4796b76454276a4d28d9b288`, unmodified).
Officially cross-compiled with mingw-w64 on Ubuntu, build script `Dockerfile.mingw` in aria2 source package. Statically linked libs (official `README.mingw`):

| Library | Version | License | Source |
|---|---|---|---|
| GMP | 6.3.0 | LGPL-3.0-or-later or GPL-2.0-or-later (used as GPL-2.0-or-later, same as aria2) | https://gmplib.org/download/gmp/gmp-6.3.0.tar.xz |
| Expat | 2.5.0 | MIT (`libs/expat-COPYING.txt`) | https://github.com/libexpat/libexpat/releases/download/R_2_5_0/expat-2.5.0.tar.bz2 |
| SQLite | 3.43.1 | Public domain | https://www.sqlite.org/2023/sqlite-autoconf-3430100.tar.gz |
| zlib | 1.3 | Zlib (`libs/zlib-LICENSE.txt`) | https://www.zlib.net/fossils/zlib-1.3.tar.gz |
| c-ares | 1.19.1 | MIT (`libs/c-ares-LICENSE.md`) | https://c-ares.org/download/c-ares-1.19.1.tar.gz |
| libssh2 | 1.11.0 | BSD-3-Clause (`libs/libssh2-COPYING.txt`) | https://libssh2.org/download/libssh2-1.11.0.tar.bz2 |

## Linux (x86_64)

`/usr/lib/NexusVL/aria2c` (AppImage `usr/lib/NexusVL/`): no official Linux binary; built from official source packages by `scripts/fetch-sidecars-linux.sh`
on Ubuntu 22.04 (script pins checksums and all build args; running it produces the same binary). Dependency libs statically linked into aria2c, only glibc dynamically linked; aria2 itself unmodified.

| Library | Version | License | Source |
|---|---|---|---|
| OpenSSL | 3.5.9 (LTS, `no-shared no-module`, legacy provider compiled in) | Apache-2.0 (`libs/OpenSSL-3-LICENSE.txt`) | https://github.com/openssl/openssl/releases/download/openssl-3.5.9/openssl-3.5.9.tar.gz |
| c-ares | 1.34.9 | MIT (`libs/c-ares-LICENSE.md`) | https://github.com/c-ares/c-ares/releases/download/v1.34.9/c-ares-1.34.9.tar.gz |
| zlib | 1.3.2 | Zlib (`libs/zlib-LICENSE.txt`) | https://github.com/madler/zlib/releases/download/v1.3.2/zlib-1.3.2.tar.gz |
| Expat | 2.11.0 | MIT (`libs/expat-COPYING.txt`) | https://github.com/libexpat/libexpat/releases/download/R_2_11_0/expat-2.11.0.tar.xz |
| SQLite | 3.54.1 | Public domain | https://www.sqlite.org/2026/sqlite-autoconf-3540100.tar.gz |
