/**
 * Convert a local filesystem path into a URL the Tauri webview can load.
 *
 * Electron registered `asset://` as a privileged scheme (fetch + CORS + streaming).
 * WebView2 on Windows does not: custom schemes are not interceptable for <img>,
 * <video>, FontFace is hit-or-miss, and fetch() fails with "Failed to fetch".
 * Tauri maps a registered protocol named `asset` to:
 *   Windows/Android: http://asset.localhost/<encodeURIComponent(path)>
 *   others:          asset://localhost/<encodeURIComponent(path)>
 */

function isAlreadyWebviewSrc(value: string): boolean {
  return (
    value.startsWith('http://asset.localhost/') ||
    value.startsWith('https://asset.localhost/') ||
    value.startsWith('asset://localhost/') ||
    value.startsWith('blob:') ||
    value.startsWith('data:')
  );
}

function convertViaTauri(filePath: string): string | null {
  try {
    const internals = (window as unknown as { __TAURI_INTERNALS__?: { convertFileSrc?: (p: string, protocol?: string) => string } })
      .__TAURI_INTERNALS__;
    if (internals?.convertFileSrc) {
      return internals.convertFileSrc(filePath, 'asset');
    }
  } catch {
    // Browser-only or non-Tauri runtime.
  }
  return null;
}

function encodePathComponent(filePath: string): string {
  // Match encodeURIComponent / Tauri convertFileSrc so Rust and JS produce the same URL.
  return encodeURIComponent(filePath);
}

function fallbackConvert(filePath: string): string {
  // Windows WebView2 intercepts custom protocols only as http://<scheme>.localhost/
  return `http://asset.localhost/${encodePathComponent(filePath)}`;
}

/** Decode a webview asset URL back to a filesystem path (legacy + current forms). */
export function assetUrlToPath(url: string): string | null {
  if (!url) return null;
  const withoutQuery = url.split(/[?#]/)[0];

  const prefixes = [
    'http://asset.localhost/',
    'https://asset.localhost/',
    'asset://localhost/',
    'http://asset.localhost',
    'https://asset.localhost',
    'asset://localhost'
  ];
  let rest: string | null = null;
  const lower = withoutQuery.toLowerCase();
  for (const prefix of prefixes) {
    if (lower.startsWith(prefix)) {
      rest = withoutQuery.slice(prefix.length);
      break;
    }
  }
  if (rest === null) {
    if (withoutQuery.toLowerCase().startsWith('asset:')) {
      rest = withoutQuery.slice('asset:'.length);
    } else {
      return null;
    }
  }
  rest = rest.replace(/^\/+/, '');
  if (!rest) return null;

  let decoded = rest;
  try {
    decoded = decodeURIComponent(rest);
  } catch {
    decoded = rest;
  }

  if (decoded.length >= 3 && (decoded[0] === '/' || decoded[0] === '\\') && /[a-zA-Z]/.test(decoded[1]) && decoded[2] === ':') {
    decoded = decoded.slice(1);
  } else if (decoded.length >= 2 && /[a-zA-Z]/.test(decoded[0]) && (decoded[1] === '/' || decoded[1] === '\\')) {
    decoded = `${decoded[0].toUpperCase()}:${decoded.slice(1)}`;
  }
  return decoded;
}

export function toAssetUrl(filePath: string): string {
  if (!filePath) return '';
  const explorer = (window as unknown as { __NEXUS_EXPLORER_PREVIEW__?: { path: string; assetUrl: string } }).__NEXUS_EXPLORER_PREVIEW__;
  if (explorer?.path && explorer.path === filePath) return explorer.assetUrl;
  if (isAlreadyWebviewSrc(filePath)) {
    return filePath;
  }
  if (filePath.startsWith('asset:') || filePath.startsWith('http://') || filePath.startsWith('https://')) {
    const recovered = assetUrlToPath(filePath);
    if (recovered) {
      return convertViaTauri(recovered) || fallbackConvert(recovered);
    }
    return filePath;
  }
  return convertViaTauri(filePath) || fallbackConvert(filePath);
}
