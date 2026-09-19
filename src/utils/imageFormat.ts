/**
 * llama.cpp's server (used for all local vision inference — see llamaServerManager.ts)
 * rejects WebP images outright with "Failed to load image or audio file": its image
 * loader (stb_image) never supported WebP, only PNG/JPEG/BMP/GIF/etc.
 *
 * This app's 3D/video capture renderers encode screenshots as WebP on purpose (much
 * smaller files for local thumbnail caching), so every real vision request — naming
 * and auto-tagging alike — was silently rejected by the model server and falling all
 * the way back to the ungrounded native-engine guess. The thumbnails themselves render
 * fine (Chromium displays WebP without issue); it's specifically the vision model's
 * own loader that can't read them.
 *
 * Converts any not-guaranteed-compatible URL to a downscaled JPEG via an Image+Canvas
 * round-trip, right before it's sent to a vision model — thumbnail caching stays WebP
 * (no change there), only the payload actually leaving for inference is affected.
 * Downscaling keeps IPC and GPU-side decode cheap during bulk naming.
 */
const MAX_VISION_EDGE = 384;

async function toDataUrl(url: string): Promise<string> {
  if (url.startsWith('data:')) return url;
  const res = await fetch(url);
  if (!res.ok) return url;
  const blob = await res.blob();
  return await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onloadend = () => resolve(String(reader.result || url));
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

export async function ensureVisionCompatibleImage(dataUrl: string): Promise<string> {
  if (!dataUrl || typeof dataUrl !== 'string') {
    return dataUrl;
  }

  let source = dataUrl;
  if (!source.startsWith('data:image')) {
    try {
      source = await toDataUrl(source);
    } catch {
      return dataUrl;
    }
    if (!source.startsWith('data:image')) return dataUrl;
  }

  return new Promise<string>((resolve) => {
    const img = new Image();
    img.onload = () => {
      try {
        const srcW = img.naturalWidth || img.width;
        const srcH = img.naturalHeight || img.height;
        if (!srcW || !srcH) {
          resolve(source);
          return;
        }
        const scale = Math.min(1, MAX_VISION_EDGE / Math.max(srcW, srcH));
        const canvas = document.createElement('canvas');
        canvas.width = Math.max(1, Math.round(srcW * scale));
        canvas.height = Math.max(1, Math.round(srcH * scale));
        const ctx = canvas.getContext('2d');
        if (!ctx) {
          resolve(source);
          return;
        }
        ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
        // JPEG is much smaller over IPC than PNG and llama.cpp's stb_image can decode it.
        resolve(canvas.toDataURL('image/jpeg', 0.82));
      } catch (_) {
        // If conversion fails for any reason, fall back to the original — better to
        // attempt inference with what we have than to silently drop the image.
        resolve(source);
      }
    };
    img.onerror = () => resolve(source);
    img.src = source;
  });
}

export async function ensureVisionCompatibleImages(dataUrls: string[]): Promise<string[]> {
  return Promise.all(dataUrls.map((url) => ensureVisionCompatibleImage(url)));
}
