# Python 3.14.10 (Android full edition)

Android full edition APK bundles python.org official Android embedded package, used to run yt-dlp. Only in Android full edition; desktop and iOS do not bundle it.

- Source: https://www.python.org/downloads/release/python-31410/
  - `python-3.14.10-aarch64-linux-android.tar.gz`, SHA256 `423c80b957330cf0ebb92b9b20f2294c292144a441bdb0ceb8c69d14928e569b`
  - `python-3.14.10-x86_64-linux-android.tar.gz`, SHA256 `6ebda1fc3f28efc5861cad397254e8ce5d81ba4f83a3cb6a0c124c3826a0e14c`
  - Both verified with official sigstore signature (publisher `hugo@python.org`)
- Unmodified: `libpython3.14.so`, extension modules (renamed to `libpy_<module>.so`), stdlib kept as-is; unused dirs like `test`, `idlelib`, `tkinter`, `ensurepip` removed (script `scripts/mobile/android-engine/build-python.sh`)
- License: Python Software Foundation License, full text in `LICENSE.txt` (original from official package)

## Libraries bundled in official package

| Library | Version | License | Where |
|---|---|---|---|
| OpenSSL | 3.5.9 | Apache-2.0, full text in `LICENSE.OpenSSL.txt` (https://github.com/openssl/openssl/blob/openssl-3.5.9/LICENSE.txt) | `libssl_python.so`, `libcrypto_python.so` (FFmpeg https also uses this) |
| SQLite | 3.53.4 | Public domain (https://sqlite.org/copyright.html) | `libsqlite3_python.so` |
| bzip2 | 1.0.8 | bzip2 license (BSD-like, https://sourceware.org/bzip2/) | compiled into `libpy__bz2.so` |
| xz / liblzma | 5.4.6 | 0BSD / public domain (https://tukaani.org/xz/) | compiled into `libpy__lzma.so` |
| zstd | 1.5.7 | BSD-3-Clause (https://github.com/facebook/zstd/blob/dev/LICENSE) | compiled into `libpy__zstd.so` |
| libffi | version bundled in official package | MIT (https://github.com/libffi/libffi/blob/master/LICENSE) | compiled into `libpy__ctypes.so` |
| mpdecimal, expat, HACL* etc. bundled in CPython source | with CPython 3.14.10 | see https://docs.python.org/3.14/license.html | compiled into `libpython3.14.so` and extension modules |

These libraries are built by CPython official build scripts (`Android/android.py`, deps from https://github.com/beeware/cpython-android-source-deps); NexusVL did not rebuild them. Source: https://www.python.org/ftp/python/3.14.10/Python-3.14.10.tar.xz
