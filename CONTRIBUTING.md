# Contributing

Thanks for helping with Nexus Asset Manager. The app is a Tauri 2 desktop project: React/TypeScript UI in `src/`, Rust host in `src-tauri/`, extra crates in `crates/`.

## Prerequisites

- Windows 10/11 (Explorer preview, NSIS installer, and the Vulkan llama-server runtime are Windows-first)
- Node.js 18+ and npm 9+
- Rust stable (MSVC toolchain) via [rustup](https://rustup.rs/)
- WebView2 (ships with Windows 10/11)
- Internet access for the first native-resource bootstrap (the archives are
  pinned and SHA-256 verified)

## Setup

```bash
npm run install
npm run dev
```

`npm run install` is the contributor shortcut for `npm ci`; use `npm ci`
directly in CI or whenever you want the standard npm command.

`npm run dev` bootstraps generated native files (Vulkan llama-server runtime + Explorer preview DLL) if they are missing, then starts `tauri dev` (Vite on port 5173 + the Rust host). `npm run build` does the same for production builds.

UI-only (browser, no native APIs):

```bash
npm run dev:ui
```

## Project map

See [README.md](README.md) for the folder layout and [docs/DEVELOPER_GUIDE.md](docs/DEVELOPER_GUIDE.md) for where new code should go.

## Pull requests

- Keep changes scoped. Match the surrounding code style.
- Do not commit `node_modules/`, `target/`, `dist/`, `vendor/llama-runtime-gpu/`, or the generated preview DLL.
- Update docs when you change commands, layout, or the build.
- Run `npm run typecheck` and `cargo check --workspace` before opening a PR.
