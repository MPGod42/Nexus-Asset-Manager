import type { AssetAPI } from '../types/nativeApi';
import { Asset, LibraryFolder, IndexingProgress } from '../types/asset';
import { IHostAPI, AssetUpdate, ScanCompleteData, ScanInterruptedData } from './types';
import { getAssetAPI } from './assetApi';

/**
 * Adapter that bridges the React app to the native (Tauri) backend.
 * Abstracts away window.assetAPI implementation details.
 */
export class HostBridge implements IHostAPI {
  private get api(): AssetAPI | undefined {
    return getAssetAPI();
  }

  async getInitialState(): Promise<{ assets: Asset[]; folders: LibraryFolder[] }> {
    try {
      if (!this.api?.getInitialState) {
        return { assets: [], folders: [] };
      }
      return await this.api.getInitialState();
    } catch (err) {
      console.warn('Failed to get initial state from host:', err);
      return { assets: [], folders: [] };
    }
  }

  async getMountedFolders(): Promise<LibraryFolder[]> {
    try {
      if (!this.api?.getMountedFolders) {
        return [];
      }
      return await this.api.getMountedFolders();
    } catch (err) {
      console.warn('Failed to get mounted folders from host:', err);
      return [];
    }
  }

  openNative(path: string): void {
    try {
      if (this.api?.openNative) {
        this.api.openNative(path);
      } else if (this.api?.openExternal) {
        this.api.openExternal(path);
      }
    } catch (err) {
      console.warn('Failed to open native file:', err);
    }
  }

  openExternal(path: string): void {
    try {
      if (this.api?.openExternal) {
        this.api.openExternal(path);
      }
    } catch (err) {
      console.warn('Failed to open external:', err);
    }
  }

  async renameAsset(assetId: string, newName: string): Promise<{ success: boolean; oldId?: string; newAsset?: Asset; error?: string }> {
    try {
      if (this.api?.renameAsset) {
        return await this.api.renameAsset(assetId, newName);
      }
      return { success: false, error: 'Rename API not available' };
    } catch (err: any) {
      console.warn('Failed to rename asset:', err);
      return { success: false, error: err?.message || 'Failed to rename asset' };
    }
  }

  async deleteAsset(assetId: string): Promise<{ success: boolean; error?: string }> {
    try {
      if (this.api?.deleteAsset) {
        return await this.api.deleteAsset(assetId);
      }
      return { success: false, error: 'Delete API not available' };
    } catch (err: any) {
      console.warn('Failed to delete asset:', err);
      return { success: false, error: err?.message || 'Failed to delete asset' };
    }
  }

  onAssetBatch(callback: (assets: Asset[]) => void): () => void {
    if (!this.api?.onAssetBatch) {
      return () => {};
    }
    return this.api.onAssetBatch(callback);
  }

  onAssetUpdates(callback: (updates: AssetUpdate[]) => void): () => void {
    if (!this.api?.onAssetUpdates) {
      return () => {};
    }
    return this.api.onAssetUpdates(callback);
  }

  onAssetRemoved(callback: (id: string) => void): () => void {
    if (!this.api?.onAssetRemoved) {
      return () => {};
    }
    return this.api.onAssetRemoved(callback);
  }

  onIndexingProgress(callback: (progress: IndexingProgress) => void): () => void {
    if (!this.api?.onIndexingProgress) {
      return () => {};
    }
    return this.api.onIndexingProgress(callback);
  }

  onScanComplete(callback: (data: ScanCompleteData) => void): () => void {
    if (!this.api?.onScanComplete) {
      return () => {};
    }
    return this.api.onScanComplete(callback);
  }

  onScanInterrupted(callback: (data: ScanInterruptedData) => void): () => void {
    if (!this.api?.onScanInterrupted) {
      return () => {};
    }
    return this.api.onScanInterrupted(callback);
  }
}

export function createHostBridge(): IHostAPI {
  return new HostBridge();
}
