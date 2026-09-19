/**
 * Make sure Tauri bundle resource paths exist for a fresh clone, CI, and local cargo.
 *
 * The Explorer preview DLL, FFmpeg sidecar, and Vulkan llama-server zip are
 * generated/downloaded (not committed). `tauri_build` still requires the paths
 * in tauri.conf.json to exist.
 *
 *   (default)         download llama runtime + FFmpeg (Windows) + build/copy the preview DLL
 *   --release         same, but build the preview DLL in release (installer)
 *   --compile-only    no downloads and no cargo; create empty resource paths so
 *                     `cargo check` / `tauri_build` can run
 */
const { spawnSync } = require('child_process');
const fs = require('fs');
const path = require('path');

const root = path.join(__dirname, '..');
const release = process.argv.includes('--release');
const compileOnly = process.argv.includes('--compile-only');

function run(script, extraArgs = []) {
  const result = spawnSync(process.execPath, [path.join(__dirname, script), ...extraArgs], {
    cwd: root,
    stdio: 'inherit',
  });
  if (result.status !== 0) {
    process.exit(result.status === null ? 1 : result.status);
  }
}

function ensureLlamaDir() {
  fs.mkdirSync(path.join(root, 'vendor', 'llama-runtime-gpu'), { recursive: true });
}

function ensureFfmpegDir() {
  fs.mkdirSync(path.join(root, 'vendor', 'ffmpeg'), { recursive: true });
}

function runCargo(args) {
  const result = spawnSync('cargo', args, {
    cwd: root,
    stdio: 'inherit',
    shell: process.platform === 'win32',
  });
  if (result.status !== 0) {
    process.exit(result.status === null ? 1 : result.status);
  }
}

if (compileOnly) {
  ensureLlamaDir();
  ensureFfmpegDir();
  run('copy-preview-handler.js', ['--stub']);
  process.exit(0);
}

if (release) {
  run('ensure-llama-runtime.js');
  run('ensure-ffmpeg-runtime.js');
  run('copy-preview-handler.js', ['--release']);
} else {
  run('ensure-llama-runtime.js');
  run('ensure-ffmpeg-runtime.js');
  run('copy-preview-handler.js');
}
