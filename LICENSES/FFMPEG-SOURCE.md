# FFmpeg source and provenance

This file applies to the FFmpeg and FFprobe executables bundled in Nexus Asset
Manager Windows installers.

## Distributed binary

- Distributor: [Gyan's FFmpeg builds](https://www.gyan.dev/ffmpeg/builds/)
- Exact package: `ffmpeg-8.1.2-essentials_build.zip`
- Exact download: [GyanD/codexffmpeg release 8.1.2](https://github.com/GyanD/codexffmpeg/releases/download/8.1.2/ffmpeg-8.1.2-essentials_build.zip)
- SHA-256: `db580001caa24ac104c8cb856cd113a87b0a443f7bdf47d8c12b1d740584a2ec`
- License: GNU GPL version 3; the complete license text is in
  [`GPL-3.0.txt`](GPL-3.0.txt).

## Corresponding source

Gyan's build page identifies the source code for its versioned release builds.
For this pinned 8.1.2 package, the upstream FFmpeg release source is available
from the FFmpeg project:

- [FFmpeg 8.1.2 source archive](https://ffmpeg.org/releases/ffmpeg-8.1.2.tar.xz)
- [FFmpeg `n8.1.2` source tag](https://github.com/FFmpeg/FFmpeg/tree/n8.1.2)
- [Gyan build and source information](https://www.gyan.dev/ffmpeg/builds/)

The package's configured components, obtained from the bundled
`ffmpeg.exe -buildconf`, are recorded below so recipients can identify the
specific GPL build being conveyed:

```text
--enable-gpl
--enable-version3
--enable-static
--disable-w32threads
--disable-autodetect
--enable-cairo
--enable-fontconfig
--enable-iconv
--enable-gnutls
--enable-libxml2
--enable-gmp
--enable-bzlib
--enable-lzma
--enable-zlib
--enable-libsrt
--enable-libssh
--enable-libzmq
--enable-avisynth
--enable-sdl2
--enable-libwebp
--enable-libx264
--enable-libx265
--enable-libxvid
--enable-libaom
--enable-libopenjpeg
--enable-libvpx
--enable-mediafoundation
--enable-libass
--enable-libfreetype
--enable-libfribidi
--enable-libharfbuzz
--enable-libvidstab
--enable-libvmaf
--enable-libzimg
--enable-amf
--enable-cuda-llvm
--enable-cuvid
--enable-dxva2
--enable-d3d11va
--enable-d3d12va
--enable-ffnvcodec
--enable-libvpl
--enable-nvdec
--enable-nvenc
--enable-vaapi
--enable-openal
--enable-libgme
--enable-libopenmpt
--enable-libopencore-amrwb
--enable-libmp3lame
--enable-libtheora
--enable-libvo-amrwbenc
--enable-libgsm
--enable-libopencore-amrnb
--enable-libopus
--enable-libspeex
--enable-libvorbis
--enable-librubberband
```

Nexus Asset Manager invokes FFmpeg and FFprobe as separate executables. The
Nexus Asset Manager source code remains available under the MIT License; this
does not change the GPLv3 terms that apply to the bundled FFmpeg components.

When changing the bundled FFmpeg version, update this file, the SHA-256 in
`scripts/ensure-ffmpeg-runtime.js`, and `THIRD_PARTY_NOTICES.md` together.
