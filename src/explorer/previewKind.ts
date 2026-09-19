import type { AssetCategory } from '../types/asset';

const MODEL_EXTS = new Set([
  'glb', 'gltf', 'obj', 'fbx', 'stl', 'ply', '3mf', 'dae', 'blend', 'usd', 'usdz', 'max', 'c4d', 'mb', 'ma'
]);
const IMAGE_EXTS = new Set([
  'png', 'apng', 'jpg', 'jpeg', 'jpe', 'jfif', 'pjpeg', 'pjp', 'webp', 'gif', 'svg', 'bmp', 'dib', 'ico',
  'avif', 'tiff', 'tif', 'tga', 'hdr', 'exr', 'psd', 'heic', 'heif'
]);
const DOCUMENT_EXTS = new Set([
  'pdf', 'txt', 'md', 'json', 'yaml', 'yml', 'xml', 'csv', 'tsv', 'js', 'ts', 'tsx', 'jsx', 'py', 'c',
  'cpp', 'h', 'hpp', 'cs', 'rs', 'go', 'html', 'css', 'scss', 'glsl', 'hlsl', 'shader', 'env', 'ini',
  'toml', 'log', 'sql', 'bat', 'sh', 'ps1'
]);
const AUDIO_EXTS = new Set([
  'mp3', 'wav', 'wave', 'ogg', 'oga', 'opus', 'flac', 'aac', 'm4a', 'aiff', 'aif', 'wma'
]);
const VIDEO_EXTS = new Set([
  'mp4', 'webm', 'mov', 'mkv', 'avi', 'wmv', 'm4v', 'flv', 'ogv'
]);
const FONT_EXTS = new Set(['ttf', 'otf', 'woff', 'woff2']);

export type ExplorerPreviewKind = AssetCategory;

export function normalizeExtension(extension: string): string {
  return extension.toLowerCase().replace(/^\./, '');
}

export function previewKindForExtension(extension: string): ExplorerPreviewKind {
  const ext = normalizeExtension(extension);
  if (!ext) return 'other';
  if (MODEL_EXTS.has(ext)) return '3d';
  if (IMAGE_EXTS.has(ext)) return 'image';
  if (AUDIO_EXTS.has(ext)) return 'audio';
  if (VIDEO_EXTS.has(ext)) return 'video';
  if (FONT_EXTS.has(ext)) return 'font';
  if (DOCUMENT_EXTS.has(ext)) return 'document';
  return 'other';
}

export function isModelExtension(extension: string): boolean {
  return previewKindForExtension(extension) === '3d';
}
