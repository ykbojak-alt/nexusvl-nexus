# FFmpeg 9.1, LGPL build (Android full edition)

`ffmpeg`, `ffprobe`, and their shared libraries bundled in Android full edition are NexusVL-built **LGPL builds** from official FFmpeg source:
no `--enable-gpl`, no `--enable-nonfree`, no x264/x265 or other GPL libraries. The build is licensed as **GNU LGPL 3.0 or later (LGPL-3.0-or-later)**,
as also shown by `ffmpeg -L`. License texts: `COPYING.LGPLv3` and referenced `COPYING.GPLv3`.

**Why LGPL 3.0, not 2.1**: FFmpeg https needs a TLS library; this build links OpenSSL 3 (Apache-2.0, the same copy from official Python package).
Apache-2.0 is incompatible with GPL/LGPL 2.x and compatible only with 3.0, so `--enable-version3` is enabled as required by FFmpeg (configure refuses OpenSSL 3 without it).
This build is used only in Android full edition (F-Droid, GitHub Releases); iOS version does not bundle ffmpeg.

APK files: `libffmpeg.so` (= ffmpeg program), `libffprobe.so` (= ffprobe program),
`libavcodec_nexusvl.so`, `libavformat_nexusvl.so`, `libavfilter_nexusvl.so`, `libavutil_nexusvl.so`, `libswscale_nexusvl.so`, `libswresample_nexusvl.so` (shared libraries).
`libavcodec_nexusvl.so` statically links LAME and dav1d (see next section).
NexusVL invokes ffmpeg/ffprobe as subprocesses only, does not link these libraries.

## Corresponding source and build method (LGPL sections 4, 6)

- Source: https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz
  - SHA256 `1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433`
  - Official signature `ffmpeg-9.1.tar.xz.asc`, FFmpeg release signing key (fingerprint `FCF986EA15E6E293A5644F10B4322F04D67658D8`)
- No source modifications
- Build script: NexusVL repo `scripts/mobile/android-engine/build-ffmpeg.sh` (version/checksums in same dir `env.sh`), Android NDK 28.2.13676358, API 26.
  `ffmpeg -version` prints complete configure parameters in `configuration:`.
- Linked libraries: OpenSSL 3.5.9 (Apache-2.0, same as official Python package, see `../python/`), system zlib (Android bundled `libz.so`, not packaged)
- Shared libraries are separate `.so` files; replacing with same-name self-built libraries works (library names have `_nexusvl` suffix; build with script above or same configure args to get same names).
  To replace LAME or dav1d: modify `build-codecs.sh` to use your source, rerun `build-codecs.sh` and `build-ffmpeg.sh`, replace `libavcodec_nexusvl.so`.

## Codec libraries linked into libavcodec

| Library | Version | License | Source | Purpose |
|---|---|---|---|---|
| LAME | 3.100 | LGPL-2.0-or-later, full text in `COPYING.LAME` (project https://lame.sourceforge.io) | https://downloads.sourceforge.net/project/lame/lame/3.100/lame-3.100.tar.gz, SHA256 `ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e` (no official signature) | MP3 encoding ("audio only" MP3 output) |
| dav1d | 1.5.5 | BSD-2-Clause, full text in `COPYING.dav1d` (Copyright © 2018-2025, VideoLAN and dav1d authors) | https://download.videolan.org/pub/videolan/dav1d/1.5.5/dav1d-1.5.5.tar.xz, SHA256 `ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e`, VideoLAN Release Signing Key (`65F7C6B4206BD057A7EB73787180713BE58D1ADC`) verified | AV1 decoding (AV1 video thumbnail generation) |

Both unmodified source; build script `scripts/mobile/android-engine/build-codecs.sh` (static libs, `-fPIC`). Neither is GPL; with them included configure still reports LGPL 3.0 or later (script checks).
LAME statically linked into libavcodec: libavcodec itself is LGPL and source/build method are provided here, satisfying LGPL "relink with modified library" requirement.

Written offer: for three years from release of a version containing this build, anyone may request copies of source packages above (FFmpeg, LAME, dav1d) via project GitHub Issues; we provide them free of charge.

## Enabled components

Only what is needed on mobile (`build-ffmpeg.sh` list):

- Protocols: file, pipe, http, https, httpproxy, tls, tcp, crypto, data, concat, subfile
- Demuxers: mov (MP4/M4A), matroska (MKV/WebM), mpegts, hls, flv, aac, mp3, ogg, wav, flac, webvtt, srt, ass, concat etc.
- Muxers: mp4, mov, ipod, matroska, webm, mpegts, adts, mp3, ogg, opus, flac, wav, webvtt, srt, ass, image2, mjpeg etc.
- Decoders: H.264, HEVC, VP8, VP9, AV1 (libdav1d), MPEG-4, MPEG-2, MJPEG, PNG, WebP, GIF, AAC, MP3, Opus, Vorbis, FLAC, ALAC, AC-3, E-AC-3, PCM, subtitles
- Encoders: AAC, MP3 (libmp3lame), MJPEG, PNG, PCM, FLAC, subtitles, wrapped_avframe (`-f null` use). No video encoders.
- All bitstream filters (including `aac_adtstoasc`), filters used for thumbnails/waveforms (scale, fps, select, signalstats, aresample etc.)
- DASH demuxer needs libxml2, not enabled (yt-dlp handles DASH download itself; ffmpeg DASH demuxer not needed)
