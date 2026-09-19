import type { ComponentType } from 'react';
import type { Asset, AssetMetadata } from '../types/asset';
import { previewKindForExtension, type ExplorerPreviewKind } from './previewKind';

export type ExplorerPreviewComponent = ComponentType<{
  asset: Asset;
  onUpdateMetadata?: (updates: Partial<AssetMetadata>) => void;
}>;

export interface ExplorerPreviewPlugin {
  kind: ExplorerPreviewKind;
  PreviewComponent: ExplorerPreviewComponent;
}

const loaders: Record<ExplorerPreviewKind, () => Promise<{ PreviewComponent: ExplorerPreviewComponent }>> = {
  '3d': () => import('../plugins/model3DPlugin').then((m) => ({ PreviewComponent: m.Model3DPreview })),
  image: () => import('../plugins/imagePlugin').then((m) => ({ PreviewComponent: m.ImagePreview })),
  document: () => import('../plugins/documentPlugin').then((m) => ({ PreviewComponent: m.DocumentPreview })),
  audio: () => import('../plugins/audioPlugin').then((m) => ({ PreviewComponent: m.AudioPreview })),
  video: () => import('../plugins/videoPlugin').then((m) => ({ PreviewComponent: m.VideoPreview })),
  font: () => import('../plugins/fontPlugin').then((m) => ({ PreviewComponent: m.FontPreview })),
  archive: () => import('../plugins/defaultPlugin').then((m) => ({ PreviewComponent: m.DefaultPreview })),
  code: () => import('../plugins/documentPlugin').then((m) => ({ PreviewComponent: m.DocumentPreview })),
  other: () => import('../plugins/defaultPlugin').then((m) => ({ PreviewComponent: m.DefaultPreview }))
};

const cache = new Map<ExplorerPreviewKind, Promise<ExplorerPreviewPlugin>>();

export function loadPreviewPlugin(extension: string): Promise<ExplorerPreviewPlugin> {
  const kind = previewKindForExtension(extension);
  let pending = cache.get(kind);
  if (!pending) {
    pending = loaders[kind]().then((mod) => ({ kind, PreviewComponent: mod.PreviewComponent }));
    cache.set(kind, pending);
  }
  return pending;
}
