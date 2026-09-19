/**
 * Download the pinned FFmpeg archive for the Rust unpacker. Node's HTTPS
 * client is used because it works with the Windows certificate stack used by
 * the build environment; Rust still verifies the same SHA-256 before unpacking.
 */
const crypto = require('crypto');
const { execFileSync } = require('child_process');
const fs = require('fs');
const https = require('https');
const path = require('path');

const URL = 'https://github.com/GyanD/codexffmpeg/releases/download/8.1.2/ffmpeg-8.1.2-essentials_build.zip';
const ARCHIVE = 'ffmpeg-8.1.2-essentials_build.zip';
const SHA256 = 'db580001caa24ac104c8cb856cd113a87b0a443f7bdf47d8c12b1d740584a2ec';
const VENDOR_DIR = path.join(__dirname, '..', 'vendor', 'ffmpeg');
// Keep the download cache outside VENDOR_DIR: Tauri bundles that directory.
const CACHE_DIR = path.join(__dirname, '..', 'vendor', '.cache', 'ffmpeg');
const STAGING_DIR = `${VENDOR_DIR}.staging`;
const INTEGRITY_FILE = '.nexus-ffmpeg.sha256';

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

function archiveIsVerified(archivePath) {
  return fs.existsSync(archivePath) && sha256File(archivePath) === SHA256;
}

function isReady() {
  return (
    fs.existsSync(path.join(VENDOR_DIR, 'ffmpeg.exe')) &&
    fs.existsSync(path.join(VENDOR_DIR, 'ffprobe.exe')) &&
    fs.existsSync(path.join(VENDOR_DIR, INTEGRITY_FILE)) &&
    fs.readFileSync(path.join(VENDOR_DIR, INTEGRITY_FILE), 'utf8').trim() === `${SHA256}  ${URL}`
  );
}

function findFile(dir, name, depth = 0) {
  if (depth > 5) return null;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isFile() && entry.name.toLowerCase() === name) return full;
    if (entry.isDirectory()) {
      const found = findFile(full, name, depth + 1);
      if (found) return found;
    }
  }
  return null;
}

function download(archivePath) {
  return new Promise((resolve, reject) => {
    const partial = `${archivePath}.partial`;
    const fail = (error) => {
      try { fs.unlinkSync(partial); } catch (_) {}
      reject(error);
    };
    const request = (currentUrl, redirects = 0) => {
      if (redirects > 8) return fail(new Error('Too many redirects downloading FFmpeg'));
      if (!currentUrl.startsWith('https:')) return fail(new Error('Refusing non-HTTPS FFmpeg download'));
      const req = https.get(currentUrl, { headers: { 'User-Agent': 'NexusAssetManager/1.0' } }, (res) => {
        if (res.statusCode >= 300 && res.statusCode < 400 && res.headers.location) {
          res.resume();
          return request(res.headers.location, redirects + 1);
        }
        if (res.statusCode !== 200) {
          res.resume();
          return fail(new Error(`HTTP ${res.statusCode} downloading FFmpeg`));
        }
        const file = fs.createWriteStream(partial);
        res.pipe(file);
        file.on('finish', () => file.close(() => {
          const actual = sha256File(partial);
          if (actual !== SHA256) {
            return fail(new Error(`SHA-256 mismatch for FFmpeg: expected ${SHA256}, got ${actual}`));
          }
          try {
            fs.renameSync(partial, archivePath);
          } catch (error) {
            return fail(error);
          }
          resolve();
        }));
        file.on('error', fail);
      });
      req.on('error', fail);
      req.setTimeout(120000, () => req.destroy(new Error('Timed out downloading FFmpeg')));
    };
    request(URL);
  });
}

async function main() {
  if (process.platform !== 'win32') return;
  fs.mkdirSync(VENDOR_DIR, { recursive: true });
  fs.mkdirSync(CACHE_DIR, { recursive: true });
  const archivePath = path.join(CACHE_DIR, ARCHIVE);
  const legacyArchivePath = path.join(VENDOR_DIR, ARCHIVE);

  // Migrate the old cache location so existing offline builds keep working,
  // while preventing the archive from being shipped with the installer.
  if (!archiveIsVerified(archivePath) && archiveIsVerified(legacyArchivePath)) {
    fs.renameSync(legacyArchivePath, archivePath);
  } else if (fs.existsSync(legacyArchivePath)) {
    fs.unlinkSync(legacyArchivePath);
  }

  if (isReady()) {
    console.log('[ensure-ffmpeg-runtime] verified sidecar ready');
    return;
  }
  if (!archiveIsVerified(archivePath)) {
    try { fs.unlinkSync(archivePath); } catch (_) {}
    console.log(`[ensure-ffmpeg-runtime] downloading ${ARCHIVE} (~105MB)...`);
    await download(archivePath);
  }

  fs.rmSync(STAGING_DIR, { recursive: true, force: true });
  fs.mkdirSync(STAGING_DIR, { recursive: true });
  execFileSync('tar', ['-xf', archivePath, '-C', STAGING_DIR], { stdio: 'inherit' });
  const ffmpeg = findFile(STAGING_DIR, 'ffmpeg.exe');
  const ffprobe = findFile(STAGING_DIR, 'ffprobe.exe');
  if (!ffmpeg || !ffprobe) {
    throw new Error('FFmpeg archive did not contain ffmpeg.exe and ffprobe.exe');
  }
  for (const name of ['ffmpeg.exe', 'ffprobe.exe', 'ffplay.exe', INTEGRITY_FILE]) {
    try { fs.unlinkSync(path.join(VENDOR_DIR, name)); } catch (_) {}
  }
  fs.renameSync(ffmpeg, path.join(VENDOR_DIR, 'ffmpeg.exe'));
  fs.renameSync(ffprobe, path.join(VENDOR_DIR, 'ffprobe.exe'));
  fs.writeFileSync(path.join(VENDOR_DIR, INTEGRITY_FILE), `${SHA256}  ${URL}\n`);
  fs.rmSync(STAGING_DIR, { recursive: true, force: true });
  console.log('[ensure-ffmpeg-runtime] verified sidecar ready');
}

main().catch((error) => {
  console.error('[ensure-ffmpeg-runtime]', error.message || error);
  process.exit(1);
});
