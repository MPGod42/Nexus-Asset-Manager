import { Asset } from '../types/asset';
import { getAssetAPI } from '../lib/assetApi';
import { extractWords, formatFileName, NameFormatStyle } from '../utils/nameFormatter';
import { render3DMultiAngleDataUrls, disposeHighResOffscreenRenderer, Physical3DProfile } from './thumbnailService';
import { assetUrlToPath, toAssetUrl } from '../utils/assetUrl';
import { loadLocalAISettings } from './settingsService';
import { yieldToMainThread } from '../utils/yieldToMain';

export { yieldToMainThread };

export interface AISuggestionResult {
  assetId: string;
  assetName: string;
  extension: string;
  thumbnailUrl: string;
  suggestions: string[];
  isLoading: boolean;
  error?: string;
}

export interface AISystemUsage {
  device: 'gpu' | 'cpu';
  deviceName: string;
  usagePercent: number;
  memoryUsedGB: number;
  memoryTotalGB: number;
  memoryPercent: number;
}

export const VISION_MODEL_SYSTEM_PROMPT = `You are a high-precision 3D asset taxonomist and naming engine.
CRITICAL RULES:
- Identify the physical object purely based on its 3D geometry, visual appearance, and shape silhouette shown in the views.
- Ignore any file names, metadata, or prior guesses.
- Never use full conversational sentences or prefixes (no "3D model of", "rendering of", etc.).
- Output strictly a JSON array of 3 concise, distinct 1-to-3 word asset names (e.g. noun or adjective + noun).
- Candidate 1: The direct primary physical noun.
- Candidate 2: Alternative functional classification or subtype.
- Candidate 3: Concise visual, material, or geometric variant.

Format strictly as JSON array of 3 strings: ["name_1", "name_2", "name_3"]`;

function collectImagePaths(urls: string[], asset: Pick<Asset, 'thumbnailUrl'>): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  const push = (value?: string) => {
    if (!value || value.startsWith('data:') || value.startsWith('blob:')) return;
    const path = assetUrlToPath(value) || (!value.startsWith('http') && !value.startsWith('asset:') ? value : null);
    if (!path || seen.has(path)) return;
    seen.add(path);
    out.push(path);
  };
  for (const url of urls) push(url);
  push(asset.thumbnailUrl);
  return out;
}

/**
 * Generate 3 diverse candidate names using the node-llama-cpp AI engine.
 */
export async function generate3DNameSuggestions(
  asset: Pick<Asset, 'id' | 'name' | 'extension' | 'path' | 'thumbnailUrl'>,
  namingCase: NameFormatStyle = 'camelCase',
  captureInput?: { screenshots?: string[]; profile?: Physical3DProfile } | string[] | string,
  _iteration: number = 0,
  _previousSuggestions: string[] = []
): Promise<string[]> {
  const ext = asset.extension.toLowerCase();
  const cleanExt = ext.startsWith('.') ? ext : `.${ext}`;

  let urlsArray: string[] = [];
  if (captureInput && typeof captureInput === 'object') {
    if ('screenshots' in captureInput && Array.isArray((captureInput as any).screenshots)) {
      urlsArray = (captureInput as any).screenshots;
    } else if (Array.isArray(captureInput)) {
      urlsArray = captureInput;
    }
  } else if (typeof captureInput === 'string') {
    urlsArray = [captureInput];
  }

  if (urlsArray.length === 0 && asset.thumbnailUrl) {
    urlsArray = [asset.thumbnailUrl];
  }

  const aiSettings = loadLocalAISettings();
  const activeModel = aiSettings.model;
  const api = getAssetAPI();

  if (!api?.aiInferVision) {
    throw new Error('AI inference API not available in current environment.');
  }

  // Never convert or ship image pixels on the UI thread — that hitch is what made
  // each name freeze the app. Rust reads the thumbnail file and converts WebP there.
  const imagePaths = collectImagePaths(urlsArray, asset);

  const result = await api.aiInferVision({
    images: [],
    imagePaths,
    assetId: asset.id,
    assetInfo: {
      extension: cleanExt,
      path: asset.path,
      name: asset.name
    },
    model: activeModel,
    namingCase,
    prompt: VISION_MODEL_SYSTEM_PROMPT,
    device: aiSettings.executionDevice,
    // Don't render a 3D thumb on the infer thread — that steals the viewport GPU
    // and is what made bulk naming hitch even after image conversion moved to Rust.
    allowRenderFallback: false
  });

  if (result && Array.isArray(result.suggestions) && result.suggestions.length > 0) {
    return result.suggestions.map((rawName: string) => {
      const words = extractWords(rawName);
      return formatFileName(words, namingCase, cleanExt);
    });
  }

  if (result?.error) {
    throw new Error(result.error);
  }

  throw new Error('AI naming model did not return any suggestions.');
}

/**
 * Capture multi-angle screenshots for 3D assets, or use thumbnail/direct URL for other assets.
 * Bulk runs skip a fresh 3-angle GPU capture (that work contends with llama.cpp on Vulkan)
 * and reuse the cached thumbnail instead.
 */
export async function ensureAssetMultiAngleCaptures(
  asset: Asset,
  options?: { preferExistingThumbnail?: boolean }
): Promise<{ screenshots: string[]; profile?: Physical3DProfile }> {
  const fallback = asset.thumbnailUrl || toAssetUrl(asset.path);
  if (options?.preferExistingThumbnail && asset.thumbnailUrl && asset.thumbnailStatus === 'ready') {
    return { screenshots: [asset.thumbnailUrl] };
  }

  const is3D = asset.category === '3d' || ['glb', 'gltf', 'obj', 'fbx', 'stl', '3mf', 'ply', 'dae', 'blend'].includes(asset.extension.toLowerCase().replace('.', ''));

  if (is3D) {
    try {
      const result = await render3DMultiAngleDataUrls(asset.path, asset.extension, 384);
      if (result && Array.isArray(result.screenshots) && result.screenshots.length > 0) {
        return result;
      }
    } catch (err) {
      console.warn('3D multi-angle render failed, falling back to thumbnail:', err);
    }
  }

  return {
    screenshots: fallback ? [fallback] : []
  };
}

/**
 * Pre-warm and initialize AI model in memory and VRAM
 */
export async function preloadAIVisionModel(modelId?: string): Promise<void> {
  const api = getAssetAPI();
  if (api?.aiLoadModel) {
    try {
      api.aiLoadModel();
    } catch (_) {}
  }
}

/**
 * Unload active AI model and GPU resources from VRAM/memory
 */
export async function unloadAIVisionModel(): Promise<void> {
  disposeHighResOffscreenRenderer();
  const api = getAssetAPI();
  if (api?.aiUnloadModel) {
    try {
      await api.aiUnloadModel();
    } catch (_) {}
  }
}
