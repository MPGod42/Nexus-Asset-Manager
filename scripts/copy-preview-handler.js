/**
 * Copy the Rust COM preview DLL into src-tauri/resources for Tauri bundling.
 *
 *   --release   rebuild the release DLL (installer / tauri build) then copy
 *   --stub      if no DLL can be produced, write an empty placeholder so tauri_build
 *               can compile during checks and CI; not a working Explorer handler)
 *
 * Always runs `cargo build` (except --stub) and copies that cargo output. A leftover
 * `target/release/Nexus3DPreviewHandler.dll` from an older commit used to be bundled
 * as-is, so reinstalls kept a blank Explorer preview.
 */
const fs = require('fs');
const path = require('path');
const { execSync } = require('child_process');

const release = process.argv.includes('--release');
const stub = process.argv.includes('--stub');
const root = path.join(__dirname, '..');
const destDir = path.join(root, 'src-tauri', 'resources');
const dest = path.join(destDir, 'Nexus3DPreviewHandler.dll');
const profile = release ? 'release' : 'debug';
const cargoOut = path.join(root, 'target', profile, 'nexus3d_preview_handler.dll');

function writeStub(reason) {
  fs.mkdirSync(destDir, { recursive: true });
  if (!fs.existsSync(dest) || fs.statSync(dest).size === 0) {
    fs.writeFileSync(dest, Buffer.alloc(0));
    console.log(`[copy-preview-handler] wrote placeholder DLL (${reason}) ->`, dest);
  } else {
    console.log('[copy-preview-handler] existing DLL left in place ->', dest);
  }
}

if (process.platform !== 'win32') {
  writeStub('Windows-only COM handler');
  process.exit(0);
}

if (stub) {
  if (fs.existsSync(cargoOut) && fs.statSync(cargoOut).size > 0) {
    fs.mkdirSync(destDir, { recursive: true });
    fs.copyFileSync(cargoOut, dest);
    console.log('[copy-preview-handler] stub: copied existing', cargoOut, '->', dest);
  } else {
    writeStub('DLL not built yet');
  }
  process.exit(0);
}

const cmd = release
  ? 'cargo build --release -p nexus3d_preview_handler'
  : 'cargo build -p nexus3d_preview_handler';
console.log(`[copy-preview-handler] ${cmd}`);
execSync(cmd, { cwd: root, stdio: 'inherit' });

if (!fs.existsSync(cargoOut) || fs.statSync(cargoOut).size === 0) {
  console.error('[copy-preview-handler] cargo did not produce', cargoOut);
  process.exit(1);
}

fs.mkdirSync(destDir, { recursive: true });
fs.copyFileSync(cargoOut, dest);
const st = fs.statSync(dest);
console.log(
  `[copy-preview-handler] Copied ${cargoOut} -> ${dest} (${st.size} bytes, ${st.mtime.toISOString()})`
);
