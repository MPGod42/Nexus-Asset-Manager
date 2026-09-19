/**
 * Downloads the Windows x64 Vulkan llama-server build into vendor/llama-runtime-gpu
 * so the Tauri bundle can ship it with the installer. No CUDA toolkit, no cudart zip.
 *
 * Idempotent: skips the download when llama-server.exe and ggml-vulkan.dll are already
 * sitting in the vendor folder. Always creates the vendor directory so Tauri resource
 * checks succeed on a fresh clone. Invoked from `scripts/ensure-native-resources.js`.
 */
const fs = require('fs');
const path = require('path');
const https = require('https');
const crypto = require('crypto');
const { execFileSync } = require('child_process');

const LLAMA_CPP_TAG = 'b10566';
const ASSET = `llama-${LLAMA_CPP_TAG}-bin-win-vulkan-x64.zip`;
const ARCHIVE_SHA256 = '68e15a0a0d07df55a695ec4d81465cf57400431d54ae19fadcb51dc919724042';
const VENDOR_DIR = path.join(__dirname, '..', 'vendor', 'llama-runtime-gpu');
const STAGING_DIR = `${VENDOR_DIR}.staging`;
const SERVER_NAME = process.platform === 'win32' ? 'llama-server.exe' : 'llama-server';
const INTEGRITY_FILE = '.nexus-runtime.sha256';
// The application starts llama-server only. Keep its libraries and all CPU
// dispatch variants, but do not ship the unrelated command-line utilities.
const UNUSED_RUNTIME_FILES = [
  'ggml-rpc-server.exe',
  'llama-batched-bench.exe',
  'llama-batched-bench-impl.dll',
  'llama-bench.exe',
  'llama-bench-impl.dll',
  'llama-cli.exe',
  'llama-cli-impl.dll',
  'llama-completion.exe',
  'llama-completion-impl.dll',
  'llama-fit-params.exe',
  'llama-fit-params-impl.dll',
  'llama-gemma3-cli.exe',
  'llama-gguf-split.exe',
  'llama-imatrix.exe',
  'llama-llava-cli.exe',
  'llama-minicpmv-cli.exe',
  'llama-mtmd-cli.exe',
  'llama-mtmd-debug.exe',
  'llama-perplexity.exe',
  'llama-perplexity-impl.dll',
  'llama-quantize.exe',
  'llama-quantize-impl.dll',
  'llama-qwen2vl-cli.exe',
  'llama-results.exe',
  'llama-template-analysis.exe',
  'llama-tokenize.exe',
  'llama-tts.exe',
  'llama.exe',
];

function isVulkanRuntime(dir) {
  return (
    fs.existsSync(path.join(dir, SERVER_NAME)) &&
    fs.existsSync(path.join(dir, 'ggml-vulkan.dll')) &&
    fs.existsSync(path.join(dir, INTEGRITY_FILE)) &&
    fs.readFileSync(path.join(dir, INTEGRITY_FILE), 'utf8').trim() === `${ARCHIVE_SHA256}  ${ASSET}`
  );
}

function sha256File(filePath) {
  const hash = crypto.createHash('sha256');
  const file = fs.openSync(filePath, 'r');
  const buffer = Buffer.allocUnsafe(1024 * 1024);
  try {
    let read;
    while ((read = fs.readSync(file, buffer, 0, buffer.length, null)) > 0) {
      hash.update(buffer.subarray(0, read));
    }
  } finally {
    fs.closeSync(file);
  }
  return hash.digest('hex');
}

function pruneUnusedTools(dir) {
  for (const name of UNUSED_RUNTIME_FILES) {
    try { fs.unlinkSync(path.join(dir, name)); } catch (err) {
      if (err.code !== 'ENOENT') throw err;
    }
  }
}

function downloadFile(url, destPath, expectedSha256) {
  return new Promise((resolve, reject) => {
    const partial = `${destPath}.partial`;
    const fail = (err) => {
      try { fs.unlinkSync(partial); } catch (_) {}
      reject(err);
    };
    const request = (currentUrl, redirects = 0) => {
      if (redirects > 8) return fail(new Error('Too many redirects downloading Vulkan llama-server'));
      if (!currentUrl.startsWith('https:')) return fail(new Error('Refusing non-HTTPS runtime download'));
      const req = https.get(currentUrl, { headers: { 'User-Agent': 'AssetManager/1.0' } }, (res) => {
        if (res.statusCode && res.statusCode >= 300 && res.statusCode < 400 && res.headers.location) {
          res.resume();
          return request(res.headers.location, redirects + 1);
        }
        if (res.statusCode !== 200) {
          res.resume();
          return fail(new Error(`HTTP ${res.statusCode} downloading ${ASSET}`));
        }
        const total = parseInt(res.headers['content-length'] || '0', 10);
        let downloaded = 0;
        const file = fs.createWriteStream(partial);
        res.on('data', (chunk) => {
          downloaded += chunk.length;
        });
        res.pipe(file);
        file.on('finish', () => {
          file.close(() => {
            if (downloaded <= 0 || (total > 0 && downloaded < total)) {
              return fail(new Error(`Incomplete download (${downloaded} of ${total} bytes)`));
            }
            const actualSha256 = sha256File(partial);
            if (actualSha256 !== expectedSha256) {
              return fail(new Error(`SHA-256 mismatch for ${ASSET}: expected ${expectedSha256}, got ${actualSha256}`));
            }
            try {
              fs.renameSync(partial, destPath);
            } catch (err) {
              return fail(err);
            }
            resolve();
          });
        });
        file.on('error', fail);
      });
      req.on('error', fail);
      req.setTimeout(120000, () => req.destroy(new Error('Timed out downloading Vulkan llama-server')));
    };
    request(url);
  });
}

function flatten(dir, marker) {
  if (fs.existsSync(path.join(dir, marker))) return;
  const stack = [{ dir, depth: 0 }];
  while (stack.length) {
    const cur = stack.pop();
    let entries;
    try {
      entries = fs.readdirSync(cur.dir, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      const full = path.join(cur.dir, entry.name);
      if (entry.isFile() && entry.name === marker) {
        if (path.resolve(cur.dir) === path.resolve(dir)) return;
        for (const name of fs.readdirSync(cur.dir)) {
          const from = path.join(cur.dir, name);
          const to = path.join(dir, name);
          if (!fs.existsSync(to)) fs.renameSync(from, to);
        }
        return;
      }
      if (entry.isDirectory() && cur.depth < 4) stack.push({ dir: full, depth: cur.depth + 1 });
    }
  }
}

async function main() {
  fs.mkdirSync(VENDOR_DIR, { recursive: true });
  if (process.platform !== 'win32') {
    console.log('[ensure-llama-runtime] skipping download (Vulkan GPU runtime is Windows/x64 only)');
    return;
  }
  if (isVulkanRuntime(VENDOR_DIR)) {
    pruneUnusedTools(VENDOR_DIR);
    console.log('[ensure-llama-runtime] vendor Vulkan runtime ready (llama-server.exe, ggml-vulkan.dll)');
    return;
  }
  const url = `https://github.com/ggml-org/llama.cpp/releases/download/${LLAMA_CPP_TAG}/${ASSET}`;
  fs.rmSync(STAGING_DIR, { recursive: true, force: true });
  fs.mkdirSync(STAGING_DIR, { recursive: true });
  const zipPath = path.join(STAGING_DIR, ASSET);
  console.log(`[ensure-llama-runtime] downloading ${ASSET} (~33MB)...`);
  await downloadFile(url, zipPath, ARCHIVE_SHA256);

  execFileSync('tar', ['-xf', zipPath, '-C', STAGING_DIR], { stdio: 'inherit' });

  try { fs.unlinkSync(zipPath); } catch (_) {}
  flatten(STAGING_DIR, SERVER_NAME);
  flatten(STAGING_DIR, 'ggml-vulkan.dll');
  pruneUnusedTools(STAGING_DIR);
  fs.writeFileSync(path.join(STAGING_DIR, INTEGRITY_FILE), `${ARCHIVE_SHA256}  ${ASSET}\n`);

  if (!isVulkanRuntime(STAGING_DIR)) {
    throw new Error('Vulkan llama-server was not found after extracting the vendor archive');
  }
  fs.rmSync(VENDOR_DIR, { recursive: true, force: true });
  fs.renameSync(STAGING_DIR, VENDOR_DIR);
  fs.writeFileSync(path.join(VENDOR_DIR, '.gitkeep'), '');
  console.log('[ensure-llama-runtime] vendor Vulkan runtime ready');
}

main().catch((err) => {
  console.error('[ensure-llama-runtime]', err.message || err);
  process.exit(1);
});
