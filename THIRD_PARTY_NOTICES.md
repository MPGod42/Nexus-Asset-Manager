# Third-party notices

Nexus Asset Manager distributes the following generated sidecars in its Windows installer. The sidecars are downloaded during a release build, verified against the pinned SHA-256 digest in this repository, and included with the installer. The repository's MIT license applies to Nexus Asset Manager source code, not to these sidecars.

## llama.cpp

The local AI runtime is built from the `llama-b10566-bin-win-vulkan-x64.zip` release asset published by [ggml-org/llama.cpp](https://github.com/ggml-org/llama.cpp/releases/tag/b10566). llama.cpp is licensed under the MIT License, Copyright (c) 2023-2026 The ggml authors. The complete license is included in [`LICENSES/llama.cpp-MIT.txt`](LICENSES/llama.cpp-MIT.txt).

## FFmpeg

Windows installers include `ffmpeg.exe` and `ffprobe.exe` from Gyan's pinned [FFmpeg 8.1.2 Essentials Build](https://github.com/GyanD/codexffmpeg/releases/tag/8.1.2). Gyan identifies its static builds as GPLv3. The applicable GPLv3 text and the exact archive URL, SHA-256, configured components, and source directions are included in [`LICENSES/GPL-3.0.txt`](LICENSES/GPL-3.0.txt) and [`LICENSES/FFMPEG-SOURCE.md`](LICENSES/FFMPEG-SOURCE.md).

Nexus Asset Manager invokes these components as separate executables. The MIT license for Nexus Asset Manager does not apply to FFmpeg or FFprobe.
