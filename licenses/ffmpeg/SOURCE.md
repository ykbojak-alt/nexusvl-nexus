# FFmpeg 9.0.2

- License: GPL-3.0-or-later (all three platform builds include `--enable-gpl --enable-version3`), full text in `COPYING.GPLv3`
- Upstream source: https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz
- Binaries on all three platforms are static builds (dependency libs linked into ffmpeg/ffprobe), include libass (subtitle burn-in), x264, x265 and other GPL components, distributed overall as GPL-3.0-or-later.
  NexusVL only invokes it as subprocess (convert, trim, subtitle burn-in, media info), does not link its code.

## macOS (arm64)

- `NexusVL.app/Contents/MacOS/ffmpeg`, `ffprobe`: https://ffmpeg.martin-riedl.de/ arm64 static build
  (build number 1789931890_9.0.2, sha256 verified on download, `scripts/fetch-sidecars.sh`)
- Build config and dependency versions:
  https://ffmpeg.martin-riedl.de/download/macos/arm64/1789931890_9.0.2/versions.txt
- Build script (includes source URLs for all dependency libs): https://git.martin-riedl.de/ffmpeg/build-script
- Enabled libs (`ffmpeg -version` configuration): libass, freetype, fontconfig, harfbuzz, libxml2, libbluray, snappy, srt, vmaf,
  libklvanc, zimg, zvbi, aom, dav1d, openh264, openjpeg, rav1e, svt-av1, libvpx, vvenc, libwebp, x264, x265, lame (mp3), opus, vorbis, theora, OpenSSL

## Windows (x64) and Linux (x86_64)

- Windows install dir `ffmpeg.exe`, `ffprobe.exe`, Linux `/usr/lib/NexusVL/ffmpeg`, `ffprobe`:
  BtbN/FFmpeg-Builds GPL static build, n9.0 branch `n9.0.2-39-g7adfbe40dc` (39 fix commits on release/9.0 after 9.0.2),
  monthly autobuild 2026-10-31 (release tag `autobuild-2026-10-31-12-59`, build script repo commit `5031c6f1082414e53688d39e521849905071070d`):
  - Windows: `ffmpeg-n9.0.2-39-g7adfbe40dc-win64-gpl-9.0.zip`, SHA256 `693f3e224bc184b40524a62ca47526cfebaf2504414021b92fe75f677ad868b9`
  - Linux: `ffmpeg-n9.0.2-39-g7adfbe40dc-linux64-gpl-9.0.tar.xz`, SHA256 `73e29a56974ae5a651133a04584c7483b21afe941e17dc91d79814a758b608d3`
  - Release page: https://github.com/BtbN/FFmpeg-Builds/releases/tag/autobuild-2026-10-31-12-59 (`scripts/fetch-sidecars-windows.ps1`, `scripts/fetch-sidecars-linux.sh` verify values and checksums.sha256)
- FFmpeg source (this version): https://github.com/FFmpeg/FFmpeg/tree/7adfbe40dc
- Build script (MIT, includes source URLs/versions for each dependency): https://github.com/BtbN/FFmpeg-Builds/tree/5031c6f1082414e53688d39e521849905071070d
- Enabled libs (`ffmpeg -buildconf`): libass, freetype, fontconfig, fribidi, harfbuzz, libxml2, libbluray, libdvdnav, libdvdread,
  aom, dav1d, kvazaar, openh264, openjpeg, rav1e, svt-av1, libvpx, vvenc, uavs3d, oapv, lcevc-dec, x264, x265, xvid, libwebp, libjxl,
  lame (mp3), opus, vorbis, theora, twolame, opencore-amr, libgme, libopenmpt, soxr, rubberband, vidstab, zimg, zvbi, aribb24, aribcaption,
  chromaprint, frei0r, lv2, lcms2, librsvg, snappy, srt, rist, libssh, zmq, vmaf, libplacebo, Vulkan, OpenCL, AMF, NVENC / CUDA (ffnvcodec),
  VAAPI, libdrm, xcb, xlib, PulseAudio, OpenAL, SDL2, GMP, OpenSSL, zlib, lzma, iconv.
  Install packages include ffmpeg and ffprobe only, not ffplay.
