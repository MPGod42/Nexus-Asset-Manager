import React from 'react';
import { Asset, AssetCategory, AssetMetadata } from '../types/asset';

export interface PluginAction {
  id: string;
  label: string;
  icon?: React.ReactNode;
  execute: (asset: Asset) => Promise<void> | void;
}

export interface IAssetPlugin {
  id: string;
  name: string;
  category: AssetCategory;
  extensions: string[];
  description: string;
  
  /** Match helper */
  canHandle: (extension: string) => boolean;

  /** Full Interactive preview component for the right panel */
  PreviewComponent: React.ComponentType<{
    asset: Asset;
    onUpdateMetadata?: (updates: Partial<AssetMetadata>) => void;
  }>;

  /** Optional custom thumbnail renderer in grid */
  ThumbnailComponent?: React.ComponentType<{
    asset: Asset;
    thumbnailUrl?: string;
  }>;

  /** Extract quick metadata on the renderer side if needed */
  extractClientMetadata?: (asset: Asset) => Promise<Partial<AssetMetadata>>;

  /** Custom format actions (e.g. wireframe toggle, export glb, convert format, copy hex) */
  getActions?: (asset: Asset) => PluginAction[];
}
