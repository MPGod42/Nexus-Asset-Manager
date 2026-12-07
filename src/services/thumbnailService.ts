import { AssetFilter } from '../domain/AssetFilter';
import { getAssetAPI } from '../lib/assetApi';
import { Asset, AssetMetadata } from '../types/asset';
import { toAssetUrl } from '../utils/assetUrl';
import { autoTagQueue } from './autoTagService';
import { jobLog } from './jobLog';

export function disposeHighResOffscreenRenderer(): void {
  // Vulkan offscreen renderer is created per call in the native host.
}

export interface Physical3DProfile {
  size: { x: number; y: number; z: number };
  radius: number;
  meshCount: number;
  vertexCount: number;
  dominantColor: { r: number; g: number; b: number };
  isMetallic: boolean;
  isFlat: boolean;
  isTall: boolean;
  isElongated: boolean;
  isCubic: boolean;
  internalMeshTags: string[];
}

const DEFAULT_3D_PROFILE: Physical3DProfile = {
  size: { x: 1, y: 1, z: 1 },
  radius: 1,
  meshCount: 1,
  vertexCount: 100,
  dominantColor: { r: 148, g: 163, b: 184 },
  isMetallic: false,
  isFlat: false,
  isTall: false,
  isElongated: false,
  isCubic: true,
  internalMeshTags: []
};

export function renderProcedural3DThumbnail(ext: string): string {
  const canvas = document.createElement('canvas');
  canvas.width = 280;
  canvas.height = 280;
  const ctx = canvas.getContext('2d');
  if (!ctx) return '';
  const grad = ctx.createLinearGradient(0, 0, 280, 280);
  grad.addColorStop(0, '#111726');
  grad.addColorStop(1, '#0f1420');
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, 280, 280);
  ctx.strokeStyle = 'rgba(56, 189, 248, 0.85)';
  ctx.lineWidth = 2;
  ctx.beginPath();
  const cx = 140, cy = 132, r = 52;
  for (let i = 0; i < 6; i++) {
    const a = (Math.PI / 3) * i - Math.PI / 2;
    const x = cx + Math.cos(a) * r;
    const y = cy + Math.sin(a) * r * 0.72;
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
  ctx.closePath();
  ctx.fillStyle = 'rgba(56, 189, 248, 0.18)';
  ctx.fill();
  ctx.stroke();
  ctx.fillStyle = '#93c5fd';
  ctx.font = '700 13px Segoe UI, sans-serif';
  ctx.textAlign = 'center';
  ctx.fillText((ext || '3D').replace('.', '').toUpperCase(), 140, 230);
  return canvas.toDataURL('image/webp', 0.88);
}

export async function render3DThumbnailDataUrl(_fileUrl: string, ext: string, filePath?: string): Promise<string> {
  const cleanExt = ext.toLowerCase().replace(/^\./, '');
  const isDCC = ['blend', 'max', 'c4d', 'mb', 'ma', 'usd'].includes(cleanExt);
  if (isDCC) {
    return renderProcedural3DThumbnail(cleanExt);
  }
  const api = getAssetAPI();
  if (filePath && api?.generateModelThumbnail) {
    try {
      const url = await api.generateModelThumbnail('', filePath);
      if (url) return url;
    } catch (err) {
      console.warn('[thumbnailService] native 3D thumbnail failed', err);
    }
  }
  return renderProcedural3DThumbnail(cleanExt);
}

export async function render3DMultiAngleDataUrls(
  filePath: string,
  ext: string,
  size = 560
): Promise<{ screenshots: string[]; profile: Physical3DProfile }> {
  const cleanExt = ext.toLowerCase().replace(/^\./, '');
  const isDCC = ['blend', 'max', 'c4d', 'mb', 'ma', 'usd'].includes(cleanExt);
  if (isDCC) {
    const single = renderProcedural3DThumbnail(cleanExt);
    return { screenshots: [single, single, single], profile: DEFAULT_3D_PROFILE };
  }
  const api = getAssetAPI();
  if (api?.generateModelThumbnailAngles) {
    try {
      const result = await api.generateModelThumbnailAngles(filePath, size);
      if (result?.screenshots?.length) {
        return { screenshots: result.screenshots, profile: { ...DEFAULT_3D_PROFILE, ...result.profile } };
      }
    } catch (err) {
      console.warn('[thumbnailService] native multi-angle 3D render failed', err);
    }
  }
  const fallback = renderProcedural3DThumbnail(cleanExt);
  return { screenshots: [fallback, fallback, fallback], profile: DEFAULT_3D_PROFILE };
}

/**
 * Procedural fallback thumbnail for video formats
 */
export function renderProceduralVideoThumbnail(ext: string): string {
  const canvas = document.createElement('canvas');
  canvas.width = 280;
  canvas.height = 280;
  const ctx = canvas.getContext('2d');
  if (!ctx) return '';

  // Sleek gradient dark background
  const grad = ctx.createLinearGradient(0, 0, 280, 280);
  grad.addColorStop(0, '#1e1b4b');
  grad.addColorStop(1, '#0f172a');
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, 280, 280);

  // Draw stylized film / play ring
  ctx.fillStyle = 'rgba(244, 63, 94, 0.15)';
  ctx.beginPath();
  ctx.arc(140, 130, 48, 0, Math.PI * 2);
  ctx.fill();

  ctx.strokeStyle = 'rgba(244, 63, 94, 0.45)';
  ctx.lineWidth = 2;
  ctx.stroke();

  // Play triangle
  ctx.fillStyle = '#f43f5e';
  ctx.beginPath();
  ctx.moveTo(134, 114);
  ctx.lineTo(154, 130);
  ctx.lineTo(134, 146);
  ctx.closePath();
  ctx.fill();

  // Label extension at bottom
  ctx.fillStyle = '#94a3b8';
  ctx.font = 'bold 12px Inter, -apple-system, sans-serif';
  ctx.textAlign = 'center';
  ctx.fillText(ext.toUpperCase().replace('.', '') || 'VIDEO', 140, 218);

  return canvas.toDataURL('image/webp', 0.88);
}

/**
 * Generate a high quality 280x280 WebP thumbnail from a random frame around 1/3rd into the video
 */
export function renderVideoThumbnailDataUrl(
  fileUrl: string
): Promise<{ url: string; duration: number; width: number; height: number }> {
  return new Promise((resolve, reject) => {
    const video = document.createElement('video');
    video.crossOrigin = 'anonymous';
    video.muted = true;
    video.playsInline = true;
    video.preload = 'auto';

    let isDone = false;
    let timeoutId: any = null;

    const cleanup = () => {
      if (timeoutId) {
        clearTimeout(timeoutId);
        timeoutId = null;
      }
      video.onloadeddata = null;
      video.onloadedmetadata = null;
      video.onseeked = null;
      video.onerror = null;
      video.pause();
      video.removeAttribute('src');
      video.load();
    };

    const captureFrame = () => {
      if (isDone) return;
      isDone = true;
      let requeuedDeferred = false;
      try {
        const vw = video.videoWidth;
        const vh = video.videoHeight;

        if (!vw || !vh) {
          cleanup();
          reject(new Error('Invalid video dimensions'));
          return;
        }

        const targetSize = 280;
        const canvas = document.createElement('canvas');
        canvas.width = targetSize;
        canvas.height = targetSize;
        const ctx = canvas.getContext('2d');
        if (!ctx) {
          cleanup();
          reject(new Error('Canvas context unavailable'));
          return;
        }

        // Modern neutral dark letterbox backdrop
        ctx.fillStyle = '#0f172a';
        ctx.fillRect(0, 0, targetSize, targetSize);

        // Aspect fit centered into 280x280
        const scale = Math.min(targetSize / vw, targetSize / vh);
        const dw = Math.round(vw * scale);
        const dh = Math.round(vh * scale);
        const dx = Math.round((targetSize - dw) / 2);
        const dy = Math.round((targetSize - dh) / 2);

        ctx.drawImage(video, dx, dy, dw, dh);
        const dataUrl = canvas.toDataURL('image/webp', 0.88);
        cleanup();
        resolve({ url: dataUrl, duration: video.duration, width: vw, height: vh });
      } catch (err) {
        cleanup();
        reject(err);
      }
    };

    timeoutId = setTimeout(() => {
      if (!isDone) {
        isDone = true;
        cleanup();
        reject(new Error('Video thumbnail capture timed out'));
      }
    }, 6000);

    let hasSeeked = false;
    const performSeek = () => {
      if (hasSeeked) return;
      const duration = video.duration;
      if (!duration || !Number.isFinite(duration) || duration <= 0) {
        return; // Wait for loadeddata / canplay when duration is known
      }

      hasSeeked = true;
      let requeuedDeferred = false;
      try {
        if (duration > 0.5) {
          // Target random frame around 1/3rd (28% - 38% into the video)
          const targetRatio = 0.28 + Math.random() * 0.10;
          const seekTime = Math.min(Math.max(0.1, duration * targetRatio), Math.max(0.1, duration - 0.2));
          video.currentTime = seekTime;
        } else {
          video.currentTime = duration * 0.33;
        }
      } catch {
        captureFrame();
      }
    };

    video.onloadedmetadata = () => {
      performSeek();
    };

    video.onloadeddata = () => {
      performSeek();
    };

    video.oncanplay = () => {
      performSeek();
    };

    video.onseeked = () => {
      if ('requestVideoFrameCallback' in video) {
        (video as any).requestVideoFrameCallback(() => {
          captureFrame();
        });
      } else {
        setTimeout(() => {
          captureFrame();
        }, 50);
      }
    };

    video.onerror = () => {
      if (!isDone) {
        isDone = true;
        cleanup();
        reject(new Error(video.error?.message || 'Video load error'));
      }
    };

    video.src = fileUrl;
  });
}

/**
 * Generate a high quality 280x280 WebP thumbnail for standard web image formats
 */
export function renderImageThumbnailDataUrl(
  fileUrl: string
): Promise<{ url: string; width: number; height: number }> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.crossOrigin = 'anonymous';
    let isDone = false;

    const timeoutId = setTimeout(() => {
      if (!isDone) {
        isDone = true;
        reject(new Error('Image thumbnail load timed out'));
      }
    }, 5000);

    img.onload = () => {
      if (isDone) return;
      isDone = true;
      clearTimeout(timeoutId);

      let requeuedDeferred = false;
      try {
        const iw = img.naturalWidth;
        const ih = img.naturalHeight;
        if (!iw || !ih) {
          reject(new Error('Invalid image dimensions'));
          return;
        }

        const targetSize = 280;
        const canvas = document.createElement('canvas');
        canvas.width = targetSize;
        canvas.height = targetSize;
        const ctx = canvas.getContext('2d');
        if (!ctx) {
          reject(new Error('Canvas context unavailable'));
          return;
        }

        // Clean dark backdrop for transparent/alpha images
        ctx.fillStyle = '#0f172a';
        ctx.fillRect(0, 0, targetSize, targetSize);

        // Aspect fit centered into 280x280
        const scale = Math.min(targetSize / iw, targetSize / ih);
        const dw = Math.round(iw * scale);
        const dh = Math.round(ih * scale);
        const dx = Math.round((targetSize - dw) / 2);
        const dy = Math.round((targetSize - dh) / 2);

        ctx.imageSmoothingEnabled = true;
        ctx.imageSmoothingQuality = 'high';
        ctx.drawImage(img, dx, dy, dw, dh);

        const dataUrl = canvas.toDataURL('image/webp', 0.85);
        resolve({ url: dataUrl, width: iw, height: ih });
      } catch (err) {
        reject(err);
      }
    };

    img.onerror = () => {
      if (!isDone) {
        isDone = true;
        clearTimeout(timeoutId);
        reject(new Error('Failed to load image element'));
      }
    };

    img.src = fileUrl;
  });
}

// Reusable AudioContext for decoding audio waveform thumbnails
let sharedAudioCtx: AudioContext | null = null;

function getAudioContext(): AudioContext {
  if (!sharedAudioCtx) {
    const AudioCtx = window.AudioContext || (window as any).webkitAudioContext;
    sharedAudioCtx = new AudioCtx();
  }
  if (sharedAudioCtx.state === 'suspended') {
    sharedAudioCtx.resume().catch(() => {});
  }
  return sharedAudioCtx;
}

/**
 * Fast, lightweight linear audio waveform thumbnail generator.
 * Decodes audio buffer and draws a clean, mirrored linear waveform on 280x280 canvas.
 */
export async function renderAudioWaveformThumbnailDataUrl(
  fileUrl: string,
  ext = 'audio'
): Promise<{ url: string; duration: number }> {
  const width = 280;
  const height = 280;

  // 1. Fetch only the first 10MB via Range request with a timeout so multi-hundred-MB
  // or multi-GB audio files never stall thumbnailing or exhaust RAM.
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 10_000);
  let arrayBuffer: ArrayBuffer;
  try {
    const response = await fetch(fileUrl, {
      signal: controller.signal,
      headers: { Range: 'bytes=0-10485759' }
    });
    if (!response.ok && response.status !== 206) {
      throw new Error(`Failed to fetch audio: ${response.statusText}`);
    }
    arrayBuffer = await response.arrayBuffer();
  } finally {
    clearTimeout(timer);
  }
  const sliceBuffer = arrayBuffer.byteLength > 10 * 1024 * 1024
    ? arrayBuffer.slice(0, 10 * 1024 * 1024)
    : arrayBuffer;

  const audioCtx = getAudioContext();
  const audioBuffer = await audioCtx.decodeAudioData(sliceBuffer);

  const rawData = audioBuffer.getChannelData(0);
  const totalSamples = rawData.length;
  const numBars = 52; // Crisp, balanced bar count for 280px viewport
  const blockSize = Math.max(1, Math.floor(totalSamples / numBars));

  const peaks: number[] = new Array(numBars);
  for (let i = 0; i < numBars; i++) {
    const start = i * blockSize;
    const end = Math.min(start + blockSize, totalSamples);
    let sumSquares = 0;
    let max = 0;
    const step = Math.max(1, Math.floor((end - start) / 64)); // fast strided sampling
    let count = 0;
    for (let j = start; j < end; j += step) {
      const val = Math.abs(rawData[j]);
      if (val > max) max = val;
      sumSquares += val * val;
      count++;
    }
    const rms = Math.sqrt(sumSquares / Math.max(1, count));
    peaks[i] = Math.max(max * 0.75 + rms * 0.25, 0.04);
  }

  // Normalize
  const maxPeak = Math.max(...peaks, 0.05);
  const normalized = peaks.map((p) => Math.min(p / maxPeak, 1.0));

  // Render to canvas
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d', { willReadFrequently: false });
  if (!ctx) throw new Error('Could not create 2D canvas');

  // Dark background with subtle radial highlight
  const bgGrad = ctx.createRadialGradient(width / 2, height / 2, 10, width / 2, height / 2, width * 0.75);
  bgGrad.addColorStop(0, '#101726');
  bgGrad.addColorStop(1, '#090d16');
  ctx.fillStyle = bgGrad;
  ctx.fillRect(0, 0, width, height);

  const centerY = height / 2;

  // Center subtle axis line
  ctx.strokeStyle = 'rgba(255, 255, 255, 0.06)';
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(18, centerY);
  ctx.lineTo(width - 18, centerY);
  ctx.stroke();

  // Waveform Bar geometry
  const paddingX = 22;
  const availableWidth = width - paddingX * 2;
  const barWidth = 3;
  const gap = (availableWidth - numBars * barWidth) / (numBars - 1);
  const maxHalfHeight = 88;

  // Gradient for waveform bars: bright cyan/sky blue on outer edges to violet/indigo center
  const barGrad = ctx.createLinearGradient(0, centerY - maxHalfHeight, 0, centerY + maxHalfHeight);
  barGrad.addColorStop(0, '#38bdf8');
  barGrad.addColorStop(0.5, '#6366f1');
  barGrad.addColorStop(1, '#38bdf8');
  ctx.fillStyle = barGrad;

  for (let i = 0; i < numBars; i++) {
    const x = paddingX + i * (barWidth + gap);
    const barH = Math.max(normalized[i] * maxHalfHeight, 2.5);
    const topY = centerY - barH;
    const heightTotal = barH * 2;

    ctx.beginPath();
    ctx.roundRect(x, topY, barWidth, heightTotal, 1.5);
    ctx.fill();
  }

  // Format badge top-left
  const cleanBadge = ext.toUpperCase().replace('.', '') || 'AUDIO';
  ctx.fillStyle = 'rgba(15, 23, 42, 0.75)';
  ctx.strokeStyle = 'rgba(255, 255, 255, 0.08)';
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.roundRect(14, 14, 46, 20, 4);
  ctx.fill();
  ctx.stroke();

  ctx.fillStyle = '#94a3b8';
  ctx.font = 'bold 9px monospace';
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText(cleanBadge, 37, 24);

  return { url: canvas.toDataURL('image/webp', 0.85), duration: audioBuffer.duration };
}

/**
 * Fast procedural fallback for audio waveforms
 */
export function renderProceduralAudioThumbnail(ext = 'audio'): string {
  const width = 280;
  const height = 280;
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d');
  if (!ctx) return '';

  const bgGrad = ctx.createRadialGradient(width / 2, height / 2, 10, width / 2, height / 2, width * 0.75);
  bgGrad.addColorStop(0, '#101726');
  bgGrad.addColorStop(1, '#090d16');
  ctx.fillStyle = bgGrad;
  ctx.fillRect(0, 0, width, height);

  const centerY = height / 2;
  const numBars = 52;
  const paddingX = 22;
  const availableWidth = width - paddingX * 2;
  const barWidth = 3;
  const gap = (availableWidth - numBars * barWidth) / (numBars - 1);
  const maxHalfHeight = 85;

  const barGrad = ctx.createLinearGradient(0, centerY - maxHalfHeight, 0, centerY + maxHalfHeight);
  barGrad.addColorStop(0, '#38bdf8');
  barGrad.addColorStop(0.5, '#6366f1');
  barGrad.addColorStop(1, '#38bdf8');
  ctx.fillStyle = barGrad;

  for (let i = 0; i < numBars; i++) {
    const x = paddingX + i * (barWidth + gap);
    const t = i / (numBars - 1);
    const wave = (Math.sin(t * Math.PI * 3.5) * 0.5 + Math.sin(t * Math.PI * 1.8) * 0.5);
    const norm = Math.max(Math.abs(wave), 0.08);
    const barH = Math.max(norm * maxHalfHeight, 2.5);
    const topY = centerY - barH;

    ctx.beginPath();
    ctx.roundRect(x, topY, barWidth, barH * 2, 1.5);
    ctx.fill();
  }

  const cleanBadge = ext.toUpperCase().replace('.', '') || 'AUDIO';
  ctx.fillStyle = 'rgba(15, 23, 42, 0.75)';
  ctx.strokeStyle = 'rgba(255, 255, 255, 0.08)';
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.roundRect(14, 14, 46, 20, 4);
  ctx.fill();
  ctx.stroke();

  ctx.fillStyle = '#94a3b8';
  ctx.font = 'bold 9px monospace';
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText(cleanBadge, 37, 24);

  return canvas.toDataURL('image/webp', 0.85);
}

const THUMB_CATEGORIES = new Set(['3d', 'video', 'image', 'audio']);
const NATIVE_3D_EXTS = new Set(['glb', 'gltf', 'obj', 'stl', 'ply']);
const NATIVE_TIMEOUT_MS = 20_000;
type Pause3dOwner = 'preview' | 'naming';

export function assetNeedsThumbnail(
  asset: Pick<Asset, 'category' | 'thumbnailUrl' | 'thumbnailStatus'>
): boolean {
  if (!THUMB_CATEGORIES.has(asset.category)) return false;
  if (asset.thumbnailStatus === 'error') return false;
  if (asset.thumbnailUrl && asset.thumbnailStatus === 'ready') return false;
  return true;
}

function supportsNative3d(ext: string): boolean {
  return NATIVE_3D_EXTS.has((ext || '').toLowerCase().replace(/^\./, ''));
}

function withTimeout<T>(promise: Promise<T>, ms: number): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('timed out')), ms);
    promise.then(
      (value) => {
        clearTimeout(timer);
        resolve(value);
      },
      (err) => {
        clearTimeout(timer);
        reject(err);
      }
    );
  });
}

function isDeferredGpuError(err: unknown): boolean {
  const msg = String(err ?? '');
  return msg.includes('deferred') || msg.includes('GPU priority');
}

function isTimeoutError(err: unknown): boolean {
  return String(err ?? '').toLowerCase().includes('timed out');
}

function persistSidecar(asset: Asset, sidecar: Partial<AssetMetadata>) {
  asset.metadata = { ...(asset.metadata || {}), ...sidecar };
  try {
    getAssetAPI()?.saveAssetMetadata?.(asset.id, { metadata: sidecar });
  } catch {
    // Host write is best-effort; the in-memory copy still drives this session.
  }
  window.dispatchEvent(
    new CustomEvent('asset-metadata-updated', {
      detail: { assetId: asset.id, metadata: asset.metadata }
    })
  );
}

// Finished thumbs are files under cache/thumbnails/{id}.webp plus SQLite
// thumbnail_url / thumbnail_status. The queue itself is in-memory and is rebuilt
// on launch from assets that still have no usable file (3d, video, image, audio).
class PriorityThumbnailQueue {
  private highPriorityQueue: Asset[] = [];
  private backgroundQueue: Asset[] = [];
  private queuedIds = new Set<string>();
  private inProgress = new Set<string>();
  private inFlight = new Map<string, Asset>();
  /** Dropped by unmount while a render is already in flight — discard the result. */
  private cancelledIds = new Set<string>();
  private completedOrFailed = new Set<string>();
  /** Explicit regenerates — these skip the "park 3D while preview is live" wait. */
  private forceIds = new Set<string>();
  /** Caps deferred-GPU retries so a stubborn GPU/driver state cannot spin forever. */
  private deferredRetries = new Map<string, number>();
  private isProcessing = false;
  private pause3d = false;
  /** Paired setPause3d(true/false) callers, kept separate so we can yield only the preview. */
  private pause3dHolds: Record<Pause3dOwner, number> = { preview: 0, naming: 0 };
  private previewYielded = false;
  private previewYieldPromise: Promise<void> | null = null;
  private previewYieldDone: (() => void) | null = null;

  /** Live mesh preview / name generation own the GPU. Callers must pair true/false;
   * holds are counted so one unpause cannot resume thumbs while another owner is active. */
  public setPause3d(paused: boolean, owner: Pause3dOwner = 'preview') {
    if (paused) this.pause3dHolds[owner] += 1;
    else this.pause3dHolds[owner] = Math.max(0, this.pause3dHolds[owner] - 1);
    const next = this.pause3dHolds.preview + this.pause3dHolds.naming > 0;
    if (next === this.pause3d) {
      this.refreshHold();
      return;
    }
    this.pause3d = next;
    this.refreshHold();
    if (!this.pause3d) this.processNext();
  }

  /** Called by the 3D inspector after it has detached so a forced thumb can run. */
  public notifyPreviewYielded() {
    this.previewYieldDone?.();
  }

  /** A live inspector can detach temporarily; an AI naming run cannot. */
  private canYieldPreview(): boolean {
    return this.pause3dHolds.preview > 0 && this.pause3dHolds.naming === 0;
  }

  /**
   * Prioritize assets that are currently visible on the user's screen ("currently watching").
   * Items found in the background queue are immediately moved straight to the top of the processing queue.
   */
  public prioritizeVisible(assets: Asset[]) {
    let hasNewPriority = false;

    for (const asset of assets) {
      if (!jobLog.isPathActive(asset.path, asset.dirPath)) continue;
      if (!assetNeedsThumbnail(asset)) continue;
      if (this.inProgress.has(asset.id) || this.completedOrFailed.has(asset.id)) continue;

      if (this.highPriorityQueue.some((a) => a.id === asset.id)) continue;

      const inBgIdx = this.backgroundQueue.findIndex((a) => a.id === asset.id);
      if (inBgIdx !== -1) {
        this.backgroundQueue.splice(inBgIdx, 1);
      }

      this.queuedIds.add(asset.id);
      this.highPriorityQueue.push(asset);
      hasNewPriority = true;
    }

    if (hasNewPriority) {
      this.emitStatus();
      this.processNext();
    }
  }

  /** First N waiting names — for the jobs modal. Does not copy the full queue. */
  public peekPending(limit: number): Array<{ id: string; name: string }> {
    const out: Array<{ id: string; name: string }> = [];
    for (const asset of this.highPriorityQueue) {
      if (out.length >= limit) return out;
      out.push({ id: asset.id, name: asset.name });
    }
    for (const asset of this.backgroundQueue) {
      if (out.length >= limit) return out;
      out.push({ id: asset.id, name: asset.name });
    }
    return out;
  }

  private emitStatus() {
    jobLog.setQueueDepth(
      'thumbnail',
      this.highPriorityQueue.length + this.backgroundQueue.length,
      this.inProgress.size
    );
    this.refreshHold();
  }

  private refreshHold() {
    const parked3d =
      this.pause3d &&
      !this.previewYielded &&
      (this.highPriorityQueue.some((a) => a.category === '3d' && !this.forceIds.has(a.id)) ||
        this.backgroundQueue.some((a) => a.category === '3d' && !this.forceIds.has(a.id)));
    if (this.previewYielded) {
      jobLog.setHold('thumbnail', 'Live preview paused so thumbnail regeneration can use the GPU');
    } else if (parked3d) {
      jobLog.setHold(
        'thumbnail',
        '3D thumbnails wait while the GPU is in use (live preview or name generation)'
      );
    } else {
      jobLog.setHold('thumbnail', null);
    }
  }

  private waitForPreviewYield(): Promise<void> {
    if (!this.pause3d || this.previewYielded) return Promise.resolve();
    if (this.previewYieldPromise) return this.previewYieldPromise;
    this.previewYieldPromise = new Promise<void>((resolve) => {
      let settled = false;
      const done = () => {
        if (settled) return;
        settled = true;
        this.previewYielded = true;
        this.previewYieldPromise = null;
        this.previewYieldDone = null;
        this.refreshHold();
        resolve();
      };
      this.previewYieldDone = done;
      window.dispatchEvent(new CustomEvent('thumbnail-preview-yield'));
      // If the inspector is not listening, do not freeze the queue.
      setTimeout(done, 800);
    });
    return this.previewYieldPromise;
  }

  private maybeResumePreview() {
    if (!this.previewYielded) return;
    // Keep the inspector detached for a whole discovered batch. Resuming after
    // every item would immediately park the next background model again.
    const stillNeeds3d =
      [...this.inFlight.values()].some((asset) => asset.category === '3d') ||
      this.highPriorityQueue.some((asset) => asset.category === '3d') ||
      this.backgroundQueue.some((asset) => asset.category === '3d');
    if (stillNeeds3d) return;
    this.previewYielded = false;
    this.refreshHold();
    window.dispatchEvent(new CustomEvent('thumbnail-preview-resume'));
  }

  public dropForFolder(folderPath: string, assetIds?: Set<string>) {
    if (!folderPath && (!assetIds || assetIds.size === 0)) return;
    this.highPriorityQueue = this.takeNotInFolder(this.highPriorityQueue, folderPath, assetIds);
    this.backgroundQueue = this.takeNotInFolder(this.backgroundQueue, folderPath, assetIds);
    for (const [id, asset] of this.inFlight) {
      if (this.shouldDrop(asset, folderPath, assetIds)) this.cancelledIds.add(id);
    }
    this.emitStatus();
  }

  public dropAll() {
    this.highPriorityQueue = [];
    this.backgroundQueue = [];
    this.queuedIds.clear();
    this.forceIds.clear();
    this.deferredRetries.clear();
    this.completedOrFailed.clear();
    for (const id of this.inProgress) this.cancelledIds.add(id);
    this.emitStatus();
  }

  private shouldDrop(asset: Pick<Asset, 'id' | 'path' | 'dirPath'>, folderPath: string, assetIds?: Set<string>): boolean {
    if (assetIds?.has(asset.id)) return true;
    if (folderPath && AssetFilter.assetBelongsToFolder(asset, folderPath)) return true;
    return !jobLog.isPathActive(asset.path, asset.dirPath);
  }

  private takeNotInFolder(queue: Asset[], folderPath: string, assetIds?: Set<string>): Asset[] {
    const keep: Asset[] = [];
    for (const asset of queue) {
      if (this.shouldDrop(asset, folderPath, assetIds)) {
        this.queuedIds.delete(asset.id);
        this.forceIds.delete(asset.id);
        this.completedOrFailed.delete(asset.id);
      } else {
        keep.push(asset);
      }
    }
    return keep;
  }

  public invalidate(assetId: string) {
    this.completedOrFailed.delete(assetId);
    this.inProgress.delete(assetId);
    this.queuedIds.delete(assetId);
    this.forceIds.delete(assetId);
    this.deferredRetries.delete(assetId);
    this.cancelledIds.delete(assetId);
    const inHighIdx = this.highPriorityQueue.findIndex((a) => a.id === assetId);
    if (inHighIdx !== -1) {
      this.highPriorityQueue.splice(inHighIdx, 1);
    }
    const inBgIdx = this.backgroundQueue.findIndex((a) => a.id === assetId);
    if (inBgIdx !== -1) {
      this.backgroundQueue.splice(inBgIdx, 1);
    }
    this.emitStatus();
  }

  public enqueue(asset: Asset, highPriority = false) {
    if (!jobLog.isPathActive(asset.path, asset.dirPath)) return;
    if (highPriority) {
      // Manual regenerate must run even when a previous attempt was marked
      // ready/error — otherwise the job never reappears in the queue.
      this.completedOrFailed.delete(asset.id);
      this.cancelledIds.delete(asset.id);
      if (asset.thumbnailStatus === 'error' || asset.thumbnailStatus === 'ready') {
        asset.thumbnailStatus = 'pending';
      }
    }
    if (!assetNeedsThumbnail(asset)) return;
    if (this.inProgress.has(asset.id)) return;
    if (!highPriority && this.completedOrFailed.has(asset.id)) return;

    if (highPriority) {
      this.forceIds.add(asset.id);
      const inBgIdx = this.backgroundQueue.findIndex((a) => a.id === asset.id);
      if (inBgIdx !== -1) {
        this.backgroundQueue.splice(inBgIdx, 1);
      }
      if (!this.highPriorityQueue.some((a) => a.id === asset.id)) {
        this.queuedIds.add(asset.id);
        this.highPriorityQueue.unshift(asset);
      }
    } else {
      if (this.queuedIds.has(asset.id) || this.highPriorityQueue.some((a) => a.id === asset.id)) return;
      if (this.backgroundQueue.some((a) => a.id === asset.id)) return;
      this.queuedIds.add(asset.id);
      this.backgroundQueue.push(asset);
    }

    this.emitStatus();
    this.processNext();
  }

  public enqueueBatch(assets: Asset[]) {
    for (const asset of assets) {
      if (!jobLog.isPathActive(asset.path, asset.dirPath)) continue;
      if (!assetNeedsThumbnail(asset)) continue;
      if (this.inProgress.has(asset.id) || this.completedOrFailed.has(asset.id)) continue;
      if (this.queuedIds.has(asset.id)) continue;
      this.queuedIds.add(asset.id);
      this.backgroundQueue.push(asset);
    }
    this.emitStatus();
    this.processNext();
  }

  private async markFailed(asset: Asset) {
    this.completedOrFailed.add(asset.id);
    this.queuedIds.delete(asset.id);
    this.forceIds.delete(asset.id);
    this.deferredRetries.delete(asset.id);
    asset.thumbnailStatus = 'error';
    autoTagQueue.notifyThumbnailUnavailable(asset.id);
    try {
      await getAssetAPI()?.markThumbnailError?.(asset.id);
    } catch {
      // Best-effort persist so the next launch skips this file.
    }
  }

  private async processNext() {
    if (this.isProcessing) return;
    if (this.highPriorityQueue.length === 0 && this.backgroundQueue.length === 0) return;

    this.isProcessing = true;
    try {
      while (this.highPriorityQueue.length > 0 || this.backgroundQueue.length > 0) {
      // 1. Prioritize currently watching (high priority) first, then background items
      const asset = this.highPriorityQueue.length > 0
        ? this.highPriorityQueue.shift()!
        : this.backgroundQueue.shift()!;

      if (!asset || this.inProgress.has(asset.id) || this.completedOrFailed.has(asset.id)) {
        if (asset) {
          this.queuedIds.delete(asset.id);
          this.forceIds.delete(asset.id);
        }
        this.emitStatus();
        continue;
      }
      if (!jobLog.isPathActive(asset.path, asset.dirPath)) {
        this.queuedIds.delete(asset.id);
        this.forceIds.delete(asset.id);
        this.emitStatus();
        continue;
      }

      const forced = this.forceIds.has(asset.id);
      // Normal discovery must not remain queued forever merely because its model
      // is open in the inspector. We can detach that preview for the batch. A
      // naming job, however, cannot yield its GPU ownership, so it still parks.
      if (this.pause3d && asset.category === '3d' && !forced && !this.canYieldPreview()) {
        this.backgroundQueue.push(asset);
        const hasRunnable =
          this.highPriorityQueue.some((a) => a.category !== '3d' || this.forceIds.has(a.id))
          || this.backgroundQueue.some((a) => a.category !== '3d' || this.forceIds.has(a.id));
        if (!hasRunnable) {
          this.emitStatus();
          this.refreshHold();
          break;
        }
        continue;
      }

      // Claim the id before any await. Regenerating a 3D thumb yields the live
      // preview first; without this, React re-enqueues the same asset as a
      // second "ghost" that then sits in the count forever.
      this.inProgress.add(asset.id);
      this.inFlight.set(asset.id, asset);
      const jobId = jobLog.beginWork('thumbnail', {
        key: asset.id,
        label: asset.name,
        path: asset.path,
        folderPath: jobLog.folderForPath(asset.path)
      });
      this.emitStatus();

      let requeuedDeferred = false;
      try {
        if (this.cancelledIds.has(asset.id)) continue;

        if (
          this.pause3d &&
          asset.category === '3d' &&
          !this.previewYielded &&
          (forced || this.canYieldPreview())
        ) {
          await this.waitForPreviewYield();
          if (this.cancelledIds.has(asset.id)) continue;
        }

        const fileUrl = toAssetUrl(asset.path);

        const api = getAssetAPI();
        let dataUrl: string | null = null;
        let finalUrl: string | null = null;
        // Tracks whether `dataUrl` is a genuine render of the asset vs. a generic
        // procedural placeholder icon (used when a real render times out). Auto-tagging
        // a placeholder would describe the icon, not the asset, so it must know the
        // difference — a plain Promise.race can't distinguish which one "won".
        let isRealRender = false;

        // Placeholder icons are fine for formats we cannot actually render
        // (DCC projects). They must not be saved for supported formats that
        // timed out — otherwise a restart treats the icon as a finished thumb
        // and never tries again.
        let persistPlaceholder = false;
        let sidecar: Partial<AssetMetadata> | undefined;

        if (asset.category === 'video') {
          if (api?.generateVideoThumbnail) {
            let requeuedDeferred = false;
      try {
              finalUrl = await withTimeout(api.generateVideoThumbnail(asset.id, asset.path), NATIVE_TIMEOUT_MS);
            } catch (err) {
              if (isTimeoutError(err)) throw err;
            }
          }

          if (!finalUrl) {
            let requeuedDeferred = false;
      try {
              const captured = await renderVideoThumbnailDataUrl(fileUrl);
              dataUrl = captured.url;
              isRealRender = true;
              sidecar = {
                video: {
                  duration: captured.duration,
                  width: captured.width,
                  height: captured.height
                }
              };
            } catch {
              throw new Error('Video thumbnail capture failed');
            }
          }
        } else if (asset.category === 'image') {
          let requeuedDeferred = false;
      try {
            const captured = await renderImageThumbnailDataUrl(fileUrl);
            dataUrl = captured.url;
            isRealRender = true;
            const megapixels = parseFloat(((captured.width * captured.height) / 1_000_000).toFixed(2));
            sidecar = {
              image: {
                width: captured.width,
                height: captured.height,
                aspectRatio: captured.height > 0 ? parseFloat((captured.width / captured.height).toFixed(2)) : 1,
                megapixels
              }
            };
          } catch {
            if (api?.generateImageThumbnail) {
              let requeuedDeferred = false;
      try {
                finalUrl = await withTimeout(api.generateImageThumbnail(asset.id, asset.path), NATIVE_TIMEOUT_MS);
              } catch (err) {
                if (isTimeoutError(err)) throw err;
              }
            }
          }
        } else if (asset.category === 'audio') {
          let requeuedDeferred = false;
      try {
            const captured = await renderAudioWaveformThumbnailDataUrl(fileUrl, asset.extension);
            dataUrl = captured.url;
            isRealRender = true;
            sidecar = { audio: { duration: captured.duration } };
          } catch {
            if (api?.generateAudioThumbnail) {
              let requeuedDeferred = false;
      try {
                finalUrl = await withTimeout(api.generateAudioThumbnail(asset.id, asset.path), NATIVE_TIMEOUT_MS);
              } catch (err) {
                if (isTimeoutError(err)) throw err;
              }
            }
          }
        } else if (!supportsNative3d(asset.extension)) {
          dataUrl = renderProcedural3DThumbnail(asset.extension);
          persistPlaceholder = true;
        } else {
          let deferredGpu = false;
          if (api?.generateModelThumbnail) {
            let requeuedDeferred = false;
      try {
              finalUrl = await withTimeout(api.generateModelThumbnail(asset.id, asset.path), NATIVE_TIMEOUT_MS);
              if (finalUrl) isRealRender = true;
            } catch (err) {
              if (isDeferredGpuError(err)) {
                deferredGpu = true;
              } else if (isTimeoutError(err)) {
                throw err;
              }
            }
          }
          if (deferredGpu) {
            jobLog.dismissWork(jobId);
            this.inProgress.delete(asset.id);
            this.inFlight.delete(asset.id);
            if (this.cancelledIds.has(asset.id)) {
              this.cancelledIds.delete(asset.id);
              this.queuedIds.delete(asset.id);
              this.forceIds.delete(asset.id);
              this.deferredRetries.delete(asset.id);
              this.emitStatus();
              continue;
            }
            const retries = (this.deferredRetries.get(asset.id) || 0) + 1;
            if (!this.pause3d && retries > 16) {
              this.deferredRetries.delete(asset.id);
              throw new Error('3D thumbnail GPU remained unavailable after retries');
            }
            this.deferredRetries.set(asset.id, retries);
            requeuedDeferred = true;
            if (forced) {
              this.highPriorityQueue.unshift(asset);
              if (this.pause3d && !this.previewYielded) {
                await this.waitForPreviewYield();
              }
            } else {
              this.backgroundQueue.push(asset);
            }
            this.emitStatus();
            await new Promise((r) => setTimeout(r, 250));
            continue;
          }
        }

        if (this.cancelledIds.has(asset.id) || !jobLog.isPathActive(asset.path, asset.dirPath)) continue;

        const shouldSave = isRealRender || persistPlaceholder;
        if (!finalUrl && dataUrl && shouldSave) {
          finalUrl = dataUrl;
          if (api?.saveThumbnail && typeof dataUrl === 'string' && dataUrl.startsWith('data:image')) {
            let requeuedDeferred = false;
      try {
              const cachedPath = await api.saveThumbnail(asset.id, dataUrl);
              if (cachedPath) {
                finalUrl = `${cachedPath.split('?')[0]}?t=${Date.now()}`;
              }
            } catch (e) {
              console.warn('[thumbnailService] saveThumbnail failed for', asset.id, e);
            }
          }
        } else if (!finalUrl && dataUrl) {
          finalUrl = dataUrl;
        }

        if (this.cancelledIds.has(asset.id)) continue;

        if (!finalUrl) {
          throw new Error('Thumbnail generation yielded no URL');
        }

        this.completedOrFailed.add(asset.id);
        this.queuedIds.delete(asset.id);
        this.forceIds.delete(asset.id);
        this.deferredRetries.delete(asset.id);

        asset.thumbnailUrl = finalUrl;
        asset.thumbnailStatus = 'ready';

        window.dispatchEvent(
          new CustomEvent('asset-thumbnail-captured', {
            detail: { assetId: asset.id, dataUrl: finalUrl }
          })
        );

        if (isRealRender) {
          if (sidecar) persistSidecar(asset, sidecar);
          autoTagQueue.enqueue(asset, finalUrl);
        } else {
          autoTagQueue.notifyThumbnailUnavailable(asset.id);
        }
        jobLog.finishWork(jobId, 'completed');
      } catch (err) {
        if (this.cancelledIds.has(asset.id)) continue;
        console.warn('[thumbnailService] thumbnail generation failed for', asset.id, asset.category, err);
        jobLog.finishWork(jobId, 'failed', err instanceof Error ? err.message : 'Thumbnail failed');
        await this.markFailed(asset);
        if (this.cancelledIds.has(asset.id)) {
          this.completedOrFailed.delete(asset.id);
          continue;
        }
      } finally {
        this.cancelledIds.delete(asset.id);
        if (!requeuedDeferred) {
          this.queuedIds.delete(asset.id);
          this.forceIds.delete(asset.id);
        }
        jobLog.dismissWork(jobId);
        this.inProgress.delete(asset.id);
        this.inFlight.delete(asset.id);
        this.emitStatus();
        this.maybeResumePreview();
        await new Promise((r) => setTimeout(r, 16));
      }
    }
    } finally {
      this.isProcessing = false;
      this.emitStatus();
    }
    const hasWork = this.highPriorityQueue.length > 0 || this.backgroundQueue.length > 0;
    if (!hasWork) {
      this.maybeResumePreview();
      return;
    }
    if (this.pause3d) {
      const hasRunnable =
        this.highPriorityQueue.some((a) => a.category !== '3d' || this.forceIds.has(a.id))
        || this.backgroundQueue.some((a) => a.category !== '3d' || this.forceIds.has(a.id));
      if (!hasRunnable) {
        this.maybeResumePreview();
        this.refreshHold();
        return;
      }
    }
    this.processNext();
  }
}

export const thumbnailQueue = new PriorityThumbnailQueue();


