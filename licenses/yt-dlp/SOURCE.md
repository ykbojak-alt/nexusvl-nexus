# yt-dlp 2026.10.26

- Source license: Unlicense, full text in `LICENSE.Unlicense`
- Install packages use the official PyInstaller directory build (includes Python interpreter and other components). Officially described as distributed overall as GPL-3.0-or-later; full text in `COPYING.GPLv3`.
  Licenses for bundled Python, OpenSSL, curl-impersonate and other components are in `_internal/THIRD_PARTY_LICENSES.txt` shipped with the directory build (included as-is).
  Downloads verify `SHA2-256SUMS.sig` with yt-dlp official public key and check SHA256.

| Platform | Official file | Installed at |
|---|---|---|
| macOS (arm64) | `yt-dlp_macos.zip` | `NexusVL.app/Contents/Resources/yt-dlp/yt-dlp_macos` |
| Windows (x64) | `yt-dlp_win.zip` (SHA256 `fd51b212cf8380c7a52ee08c0d6be7f3c59b2f2c832eaf7b45acfae6eab57419`) | install dir `yt-dlp\yt-dlp.exe` |
| Linux (x86_64) | `yt-dlp_linux.zip` (SHA256 `f34053415136e55073dd64ba5326d161ecc23ce0e98c081d8752867b37809450`) | `/usr/lib/NexusVL/yt-dlp/yt-dlp_linux` |

- Upstream source and releases: https://github.com/yt-dlp/yt-dlp/releases/tag/2026.10.26
- After install, NexusVL can auto-update yt-dlp (same official release download and signature verification); new version is placed in data dir and does not modify the bundled copy.
