# deno 2.9.8

- License: MIT, full text in `LICENSE.md` (from https://github.com/denoland/deno/blob/v2.9.8/LICENSE.md)
- Install packages use the official binary, unmodified. NexusVL invokes it as a standalone program for yt-dlp YouTube JS challenge (`--js-runtimes deno:<path>`), does not link its code.

| Platform | Official file | SHA256 | Installed at |
|---|---|---|---|
| macOS (arm64) | `deno-aarch64-apple-darwin.zip` | `9f0bf660393da2eaff044cdc7444cb08c73f235849b61d224d825a194ce7c98e` | `Contents/MacOS/deno` (preserves Deno official code signature) |
| Windows (x64) | `deno-x86_64-pc-windows-msvc.zip` | `cba84b26e0df5ae7f74fc66b86a95b866872a86292ebd84fa1e959927edd93bf` | install dir `deno.exe` |
| Linux (x86_64) | `deno-x86_64-unknown-linux-gnu.zip` | `e890975bc2549807bbcc0b584ffafda72cc7c93349dd99c80483dd784f6c4609` | `/usr/lib/NexusVL/deno` |

- Third-party components bundled in deno (V8 etc.) licenses are in deno source: https://github.com/denoland/deno/tree/v2.9.8
- Upstream source and release: https://github.com/denoland/deno/releases/tag/v2.9.8
