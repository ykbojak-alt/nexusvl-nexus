# NexusVL

English | [README.en.md](README.en.md)

A local media download and management tool for macOS, Windows, and Linux. Paste a link, or click "Download" next to a video in your browser - NexusVL picks a quality, downloads, saves a usable file, and puts it into a searchable library.
AI assistants like Claude and Cursor can also use it through MCP to download, find media, and transcribe. Files, library, and sign-in state stay on your computer. Open source, AGPL-3.0.

![Downloads](screenshots/downloads.png)

## What it can do

- **Download**: videos and audio from YouTube, Bilibili, X, Douyin/TikTok, Instagram and other sites (web pages via yt-dlp), M3U8 (HLS) streams and direct media links.
  Before downloading you can see size for each quality; playlists, multi-video posts, Bilibili parts can be selected; live streams can be recorded with "Record from now" and finished with "Stop and save".
- **Signed-in content**: sign in once in NexusVL's sign-in window, or use browser extension to pass browser sign-in state (see "Sign-in" below).
- **Clear failure reasons**: needs sign-in, needs verification, region restricted, blocked by network, video removed, DRM protected, etc. Each has a clear message and next action, not a generic "failed".
- **Library**: downloaded files are added automatically; search by title, tags, and subtitle text; convert formats (MP4, WebM, MOV, ProRes, MP3, FLAC...), trim precisely, combine, change audio track, generate and burn subtitles, show in Finder/Explorer.
  You can organize with your own AI model (DeepSeek, OpenAI, local Ollama..., your key) by content, add tags; generated categories can be renamed/merged and new downloads can be filed automatically. Only title, description, and source are sent; if content is unclear, cover and start of subtitles (up to 300 chars) may be attached.
- **Speech to text**: videos without subtitles can be transcribed locally into subtitles and transcript (faster-whisper, audio not uploaded).
- **Send to AI**: package a video as transcript + key frames into clipboard, paste into AI chat so it can understand video content.
- **Copied link download**: copy a video link and open NexusVL within 1 minute - it asks once on Downloads page whether to download (nothing pops up at copy time); you can also paste directly in NexusVL.
- **Browser extension**: download button and quality menu appear next to videos on web pages, progress shown in corner; toolbar panel lists videos/audio/images found on page, recent finds also appear in NexusVL sidebar.
  On YouTube, X, Xiaohongshu, Bilibili, TikTok, Douyin, Instagram, Facebook, "Download" button is placed in site action row (next to like/share), and in feeds each post gets its own video button;
  Xiaohongshu image posts and X image posts can download original images; videos with subtitles can download subtitles (SRT) from menu.
- **Save webpage**: right-click "Save this webpage", or extension panel "Save > Save as webpage" - saves whole page as .html with images, fonts, styles and current video frame inside file, can open offline; if NexusVL is open it goes to library.
- **Site replay**: right-click "Replay site..." to record requests when opening page (optionally same-site linked pages, up to 30 pages) into library; later NexusVL replays locally, original site scripts run, clickable/pageable, works offline.
- **AI rebuild as editable project**: when [magpie](https://github.com/yetone/magpie) is installed, magpie model can write a clean HTML/CSS project from replayed page, compare with original screenshot and revise (up to 3 rounds). Uses magpie model quota.
- **AI assistant**: MCP server provides download, convert, subtitles, trim, combine, library search, organize, presets, send-to-AI tools; you can disable all or part of them, each call is logged.
- **Languages**: UI, messages, and CLI support English and Русский. Follows system by default, can be changed in Settings.

## Installation

Download from [Releases](https://github.com/ykbojak-alt/nexusvl-nexus/releases). macOS 12+, Windows 10+ (x64), Linux (x64; .deb or AppImage). yt-dlp, ffmpeg, aria2, deno are bundled; ready to use.

## Sign-in

NexusVL does not read browser cookies/passwords directly. Sign in in NexusVL's built-in sign-in window once; NexusVL stores site sign-in state in its own data dir and uses it when downloading. You can clear per-site or all sign-ins in Settings.

Browser extension can also pass browser sign-in for supported flows when enabled.

## AI assistant / MCP

NexusVL provides local MCP server (`nexusvl mcp --stdio`) and CLI. In AI Assistant page you can configure Claude Desktop/Cursor/Claude Code. You can disable AI access entirely or per tool; advanced mode allows AI to pass yt-dlp/aria2/ffmpeg args. AI assistant cannot see your sign-in cookies; when it asks NexusVL to download, it uses same NexusVL sign-in state as you. Every action is recorded in "What AI did recently".

## Development

See `AGENTS.md` for dev/test rules and `docs/DESIGN.md` for architecture. UI spec: `docs/design/README.md`. Motion: `docs/MOTION.md`. i18n: `docs/I18N.md`.

## License

AGPL-3.0-or-later for NexusVL code. See `LICENSE`, `THIRD_PARTY_NOTICES.md`, `docs/LICENSING.md`.
