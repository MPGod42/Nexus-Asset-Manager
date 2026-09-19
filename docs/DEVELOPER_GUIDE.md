# Developer guide

Where new code goes. The UI is a React app in `src/`. The host is a Tauri/Rust process in `src-tauri/`, with extra crates under `crates/`.

## Frontend (`src/`)

| Folder | Role |
| --- | --- |
| `components/` | Presentational UI. Props in, callbacks out. No native I/O. |
| `hooks/` | React state and orchestration. |
| `lib/` | Native host bridge, `window.assetAPI`, storage adapters. |
| `domain/` | Pure functions (filter, sort, categorize). No React, no Tauri. |
| `services/` | Thumbnails, auto-tag, settings, AI naming. |
| `plugins/` | Inspector viewers per asset type. |
| `utils/` | Shared helpers (URLs, audio decode, HWND occlusion). |
| `types/` | Shared TypeScript types. |
| `workers/` | Web workers. |

Dependency direction: **components → hooks → (domain \| lib \| services)**. `lib/` talks to Tauri. `domain/` stays pure and independent from the UI.

## Backend (`src-tauri/`)

| Path | Role |
| --- | --- |
| `src/main.rs` | Desktop entry. Calls `nexus_asset_manager::run()`. |
| `src/lib.rs` | Tauri builder, plugins, invoke handler. |
| `src/commands/` | IPC commands, split by domain (`library`, `asset`, `thumbnail`, `viewport`, `ai`, …). |
| `src/database.rs` | SQLite library. |
| `src/sync.rs` / `scanner.rs` / `watcher.rs` | Folder indexing. |
| `src/ai/` | Local llama.cpp vision server. |
| `src/viewport3d.rs` | In-app Vulkan viewport. |

`crates/nexus-vk` is the renderer used by the in-app viewport, 3D thumbnails, and the Explorer preview DLL (`crates/preview-handler`).

New `#[tauri::command]` functions belong in the matching file under `src/commands/`, then in the `invoke_handler!` list in `src/lib.rs`.

## Commands

```bash
npm run dev          # bootstrap native resources, then Tauri + Vite
npm run dev:ui       # Vite only
npm run typecheck     # TypeScript type-check
cargo check --workspace # Rust workspace compile-check
npm run build        # download/build native resources, then NSIS installer
npm run ensure:resources  # download llama runtime + build preview DLL (no app)
npm run test:installer # elevated, clean-Windows installer smoke test
```

The llama.cpp Vulkan runtime and `Nexus3DPreviewHandler.dll` are generated into `vendor/llama-runtime-gpu/` and `src-tauri/resources/` (gitignored). `scripts/ensure-native-resources.js` creates them; `src-tauri/build.rs` writes empty placeholders if cargo runs without npm so `tauri_build` does not fail on a clean tree. Debug builds do not copy the llama DLLs into `target/debug` — the app loads them from `vendor/` so a running `llama-server` cannot lock the copy.

## Installer smoke test

After `npm run build`, run `npm run test:installer` from an elevated PowerShell
session on a clean Windows VM. It installs the production NSIS bundle silently,
checks the installed resources and Explorer Preview Pane registration, invokes
the installed executable's non-interactive scan/FFmpeg smoke test, then
uninstalls with `/CLEARAPPDATA` and verifies application-data and registration
cleanup. The script refuses to run if it finds an existing installation or
`%APPDATA%\\asset-manager`, so it cannot silently erase a real local library.
Pass `-UpgradeInstallerPath` to exercise a second (newer) installer; otherwise
the same bundle is run again to cover the reinstall path.

The CI workflow exposes the same clean-machine test through **Run workflow**
(`workflow_dispatch`) without adding its release-build cost to every pull
request.
