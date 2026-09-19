// Adapter interfaces implemented by the host bridge and storage backends.

import { Asset, AssetMetadata, LibraryFolder, IndexingProgress } from '../types/asset';

export interface AssetUpdate {
  id: string;
  size?: number;
  modifiedAt?: number;
  createdAt?: number;
  thumbnailStatus?: 'pending' | 'generating' | 'ready' | 'error' | 'none';
  thumbnailUrl?: string;
  metadata?: AssetMetadata;
}

export interface ScanCompleteData {
  folderPath: string;
  totalFound: number;
  checkedDirs?: number;
  changedDirs?: number;
  isUsnUnchanged?: boolean;
}

export interface ScanInterruptedData {
  folderPath: string;
  reason?: string;
}

export interface IHostAPI {
  getInitialState(): Promise<{ assets: Asset[]; folders: LibraryFolder[] }>;
  getMountedFolders(): Promise<LibraryFolder[]>;
  openNative(path: string): void;
  openExternal(path: string): void;
  renameAsset?(assetId: string, newName: string): Promise<{ success: boolean; oldId?: string; newAsset?: Asset; error?: string }>;
  deleteAsset?(assetId: string): Promise<{ success: boolean; error?: string }>;
  onAssetBatch(callback: (assets: Asset[]) => void): () => void;
  onAssetUpdates(callback: (updates: AssetUpdate[]) => void): () => void;
  onAssetRemoved(callback: (id: string) => void): () => void;
  onIndexingProgress(callback: (progress: IndexingProgress) => void): () => void;
  onScanComplete(callback: (data: ScanCompleteData) => void): () => void;
  onScanInterrupted?(callback: (data: ScanInterruptedData) => void): () => void;
}

export interface IStorageAdapter {
  get<T>(key: string): T | null;
  set<T>(key: string, value: T): void;
  remove(key: string): void;
  clear(): void;
}
