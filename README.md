# Nexus Asset Manager

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Nexus Asset Manager is a fast, local-first Windows app for browsing and
inspecting 3D models, textures, images, audio, video, and documents in one
place.

It is built for large asset folders: add a library, keep working in Explorer,
and use Nexus when you need a quick visual overview or a closer look.

> **Platform:** Windows 10 and 11 are supported. A modern WebView2 runtime is
> included with current Windows installations.

## In action

<p align="center">
  <img src="docs/screenshots/3d-inspection.png" alt="A 3D model open in the Nexus inspection viewport" width="49%" />
  <img src="docs/screenshots/media-preview.png" alt="An image asset open in the Nexus preview pane" width="49%" />
</p>
<p align="center"><em>Inspect 3D models and images in a dedicated preview pane.</em></p>

<p align="center">
  <img src="docs/screenshots/music-preview.png" alt="An audio asset with spectrogram and playback controls in Nexus" width="49%" />
  <img src="docs/screenshots/video-preview.png" alt="A video asset playing in the Nexus preview pane" width="49%" />
</p>
<p align="center"><em>Preview audio with a spectrogram and play video without leaving the library.</em></p>

<p align="center">
  <img src="docs/screenshots/ai-suggestions.png" alt="Local AI naming and tag suggestions in Nexus" width="49%" />
  <img src="docs/screenshots/explorer-preview.png" alt="A supported 3D model shown in the Windows Explorer Preview Pane" width="49%" />
</p>
<p align="center"><em>Use local AI suggestions and preview supported 3D files directly in Windows Explorer.</em></p>

## Install

1. Open the [latest release](../../releases/latest).
2. Download `Nexus Asset Manager_…_x64-setup.exe`.
3. Run the installer, then launch Nexus Asset Manager from the Start menu.
4. Add a folder to start browsing your assets.

You do not need Node.js, Rust, or any developer tools to use the installer.

## Highlights

- Browse large folders with a responsive, virtualized asset grid.
- Preview 3D models, images, audio, video, and documents without leaving your library.
- Inspect 3D models in a native viewport and generate model thumbnails.
- Keep an eye on libraries as files change with background indexing and folder watching.
- Use the Windows Explorer Preview Pane for `.glb`, `.gltf`, `.obj`, `.stl`, and `.ply` files.
- Optionally use local vision models to suggest asset names and tags.

Your library data is stored locally in `%APPDATA%\asset-manager`.

## Build from source

This section is for contributors and developers. You will need Node.js 18+,
npm 9+, Rust with the MSVC toolchain, and the Windows `tar` command (included
with supported Windows versions). The first production build also downloads
the pinned, checksum-verified llama.cpp and FFmpeg runtime archives, so it
needs an internet connection.

```bash
npm run install
npm run build
```

`npm run install` installs the exact dependency versions in `package-lock.json`.
`npm ci` is the equivalent standard npm command for CI and other clean setups.

The build creates a Windows installer in `target/release/bundle/nsis/`. During
development, use `npm run dev` to launch the app with live reload.

The build prepares the generated native resources it needs automatically. They
are not committed to the repository.

## Explorer preview

After Nexus has been launched once or installed, select a supported 3D file in
Windows Explorer and press <kbd>Alt</kbd> + <kbd>P</kbd> to open Explorer's
Preview Pane.

## Contributing and support

Found a bug or have an idea? Please use the issue templates. Contributions are
welcome; see [CONTRIBUTING.md](CONTRIBUTING.md) for setup and project guidance.

For security reports, follow [SECURITY.md](SECURITY.md) rather than opening a
public issue.

## License

Nexus Asset Manager source code is available under the [MIT License](LICENSE).
Windows releases also include verified llama.cpp and FFmpeg sidecars under
their own terms. See [NOTICE](NOTICE) and
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for details.
