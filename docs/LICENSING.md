# Licensing and business model

## Conclusion

NexusVL code (Rust core, desktop, CLI, MCP server, browser extension, Skill, mobile) is licensed AGPL-3.0-or-later (maintainer decision 2026-11-26, previously MIT). The roadmap is to gradually relax to MIT and then Unlicense by star milestones, see "License roadmap" below. Open source, fully free, donations only.

## Dependency licenses

| Project | License | How NexusVL uses it | Impact |
|---|---|---|---|
| yt-dlp | Source Unlicense; official PyInstaller bundled executables are GPLv3+ (bundle GPL components) | Subprocess | Distributing official binaries requires GPLv3 text and source acquisition method; pip/source build has no such obligation |
| FFmpeg | LGPL 2.1+; builds with x264/x265 etc. GPL components become GPL overall | Subprocess | Distribute with corresponding license and source acquisition method. Bundled builds are GPLv3 (macOS martin-riedl.de, Windows/Linux BtbN gpl builds; BtbN also has lgpl builds) |
| aria2 | GPLv2+ with OpenSSL exception | Subprocess | Same as above. Exception targets old OpenSSL license; macOS/Linux builds linked with OpenSSL 3 (Apache-2.0) are distributed as GPL-3.0-or-later under "or later version"; Windows official build uses Windows SChannel, no OpenSSL |
| faster-whisper, CTranslate2, Whisper code/models | MIT | Subprocess (Python) | Keep copyright notice |
| Buzz | MIT | Interaction reference only, no code used | None |
| cobalt | API AGPL-3.0, web CC-BY-NC-SA-4.0, name/trademark not licensed | Ideas reference only, no code used | Do not copy code, do not use name for promotion |
| cat-catch | GPL-3.0 (1.0 was MIT), README requests derivative extensions be open source | Ideas reference only, sniffing rules written independently | No code copied. GPL-3.0 and AGPL-3.0 can be combined, but copied-in code would block MIT relicensing, so still do not copy |
| Tauri | MIT / Apache-2.0 | Linked | Keep notices |
| GTK 3, WebKitGTK 4.1 and other system libs (Linux AppImage only) | mostly LGPL-2.1+ | Dynamic link, unmodified | Include license and source acquisition (`licenses/linux-appimage-libs.md`, Ubuntu source packages); .deb uses system libs, not bundled |
| Geist fonts | OFL 1.1 | Bundled | Include OFL text (`licenses/geist/OFL.txt`) |
| deno | MIT | Subprocess (yt-dlp YouTube JS challenge) | Keep notice (`licenses/deno/`) |
| UI open-source components: affectUI free components, React, Motion, Sonner, Hugeicons Free, @tauri-apps/api | MIT (tslib is 0BSD) | Bundled in UI and extension panel | Keep copyright and license texts (`licenses/affectui/`, `licenses/hugeicons/`, `licenses/npm-packages.md`); paid UI libs reference only, code not in repo |
| Rust dependencies (418 crates) | mostly MIT / Apache-2.0; also BSD, ISC, Zlib, MPL-2.0, Unicode-3.0 etc. | Linked | Keep notices (`licenses/rust-crates.md`); MPL-2.0 crates unmodified, source URLs listed |
| Editor/export engine GPU stack (planned, not yet in `Cargo.toml`): `wgpu`, `glyphon`, GPU-surface crate, `png` | MIT / Apache-2.0 (verify per crate at add time) | Linked (E3–E5) | Planned only — see `docs/ROADMAP-EDITOR.md` §4 and `licenses/README.md` "Planned dependencies"; rerun `gen-licenses.py` when the crates land |

## Does subprocess GPL "infect" NexusVL?

GPL FAQ on aggregation vs derivative work: programs communicating by fork/exec, pipes, command-line args are usually independent programs; sharing address space (static/dynamic linking) or exchanging complex internal data structures counts as one work. NexusVL uses yt-dlp, ffmpeg, aria2 only as subprocesses with CLI args and stdout/stderr parsing, so NexusVL itself is not GPL-constrained and can use any license.

But bundling these GPL binaries in NexusVL install packages is "aggregate distribution"; GPL obligations for those binaries remain: include license text, provide corresponding source or written source offer. `THIRD_PARTY_NOTICES.md` already lists them; follow it for releases. To reduce hassle: use BtbN LGPL ffmpeg build; use yt-dlp Python package instead of official single-file build; or do not bundle tools and download from official sources on first run.

## Extension and cat-catch

The risk is whether GPL "derivative work" copies protected expression. NexusVL extension sniffing logic (classify by Content-Type/extension, read M3U8 lists) is generic, code written independently, UI from own design, so not a derivative work. Under AGPL, copying cat-catch code would be license-compatible, but that part would block future MIT/Unlicense relicensing, adding rewrite burden to roadmap. Watch this in code review.

## License roadmap (decided 2026-11-26)

| When | NexusVL code |
|---|---|
| Now | AGPL-3.0-or-later |
| 5,000 GitHub stars | Start gradual switch to MIT |
| 10,000 GitHub stars | Start switch to Unlicense |

AGPL now means anyone building a product (including network service) from NexusVL code must publish modified source; after project grows, relax to make core library/MCP server easier to embed.

This is a long-term investment and means rewriting some foundational parts. To relicense a code block, every line in it must be relicensable:

- Maintainer-written: relicense directly.
- External contributors: contributors must agree to CLA before first PR merge (CLA decided 2026-11-26, text in `CONTRIBUTING.md`), allowing future release under any OSI-approved open-source license or public-domain dedication (but never closed source), so relicense is possible.
  External code merged before CLA (none now) requires author consent; if not, rewrite that part.
- Code copied from other GPL/AGPL projects: cannot relicense, must rewrite.
- Third-party dependencies (MIT, Apache-2.0 etc.): no change, keep their notices.

Bundled yt-dlp, FFmpeg, aria2 are standalone programs with their own licenses, outside relicensing scope.

To make future relicensing easy, do now: do not copy GPL/AGPL project code into repo (cat-catch, cobalt API part), confirm CLA before merging external PRs, keep git history authors real/contactable.

### Why MIT was originally chosen (reference)

The most valuable part of the project is the "download, organize, hand to AI" chain and design; technical barrier is not high, GPL would not stop copying. MIT makes others more willing to embed NexusVL core library or MCP server in their tools, important for word-of-mouth growth.

## Open source or closed source

Open source is recommended given this software's situation.

Distribution channels are mostly self-operated. Apple App Review Guideline 5.2.3 disallows apps that download media from third-party sites without authorization; Downie has stayed off Mac App Store, sold via website and Setapp. Chrome Web Store explicitly prohibits extensions that can download YouTube videos (violation code Blue Zinc); extension likely needs manual install or Edge/Firefox store with YouTube support removed. Without store endorsement, open source is the cheapest way to let users trust "this thing doesn't steal data".

Legal risk is real. On 2020-10-23 RIAA used DMCA anti-circumvention to have GitHub take down youtube-dl; restored 2020-11-16. In German Uberspace case, Hamburg Regional Court ruled 2023-03-31 hosting provider liable for youtube-dl website (310 O 316/21), Hamburg Higher Regional Court upheld 2024-11-21, Federal Court of Justice dismissed appeal 2025-10. Paid closed-source downloaders are more likely to be treated as commercial infringement tools, larger attack surface than open-source projects. After takedown, open-source code remains in everyone's hands.

NexusVL core capability stands on open-source tools. yt-dlp needs updates every few weeks as sites change; community maintenance is lighter than chasing fixes alone.

## Decided: fully free, donations only (2026-09-26)

Maintainer decided not to sell install packages: all free, only GitHub Sponsors, Ko-fi, or Buy Me a Coffee donation links. This fits legal analysis above: no commercial revenue makes it harder to frame as "profiting from infringement tool". Note signing certificates cost money: macOS notarization needs Apple Developer account ($99/year); without signing users see "cannot verify developer". Windows without signing gets SmartScreen warning; open-source projects can apply for SignPath free signing. Put donation links in "Settings › About" and README, no donation popups.
