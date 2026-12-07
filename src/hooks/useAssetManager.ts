import { useState, useEffect, useRef, useCallback } from 'react';
import { Asset, LibraryFolder, IndexingProgress } from '../types/asset';
import { IHostAPI } from '../lib/types';
import { AssetFilter } from '../domain/AssetFilter';
import { BatchProcessor } from '../domain/BatchProcessor';
import { jobLog } from '../services/jobLog';

interface AssetManagerState {
  assets: Asset[];
  folders: LibraryFolder[];
  isLoading: boolean;
  error: string | null;
  indexingProgress: IndexingProgress;
}

interface AssetManagerActions {
  addAssets: (assets: Asset[]) => void;
  updateAsset: (id: string, updates: Partial<Asset>) => void;
  replaceAsset: (oldId: string, updatedAsset: Asset) => void;
  removeAsset: (id: string) => void;
  removeAssetsInFolder: (folderPath: string) => void;
  addFolder: (folder: LibraryFolder) => void;
  removeFolder: (folderId: string) => void;
  resetLibrary: () => void;
}

/** A global indicator is an aggregate of root-level state, never the last event. */
function aggregateIndexingProgress(folders: LibraryFolder[]): IndexingProgress {
  const active = folders.find(f => f.status === 'scanning');
  if (!active) {
    return { isIndexing: false, totalFound: 0, processed: 0, phase: 'idle' };
  }
  return {
    isIndexing: true,
    folderPath: active.path,
    totalFound: active.assetCount,
    processed: active.scannedDirs || 0,
    totalDirs: active.totalDirs,
    scannedDirs: active.scannedDirs,
    phase: 'scanning'
  };
}

/**
 * Main hook for managing asset library state
 * Orchestrates asset discovery, updates, and folder management
 */
export function useAssetManager(host: IHostAPI): AssetManagerState & AssetManagerActions {
  const [state, setState] = useState<AssetManagerState>({
    assets: [],
    folders: [],
    isLoading: true,
    error: null,
    indexingProgress: {
      isIndexing: false,
      totalFound: 0,
      processed: 0,
      phase: 'idle'
    }
  });

  // Fast ID map for O(1) lookups
  const assetMapRef = useRef(new Map<string, Asset>());
  
  // Batch processor for ingesting asset batches smoothly
  const batchProcessorRef = useRef<BatchProcessor<Asset> | null>(null);

  // Initialize batch processor
  useEffect(() => {
    if (!batchProcessorRef.current) {
      batchProcessorRef.current = new BatchProcessor<Asset>({
        onFlush: (assets) => {
          setState(prev => ({
            ...prev,
            assets: [...prev.assets, ...assets]
          }));
          // Update assetMap
          assets.forEach(a => assetMapRef.current.set(a.id, a));
        },
        flushSize: 200,
        flushDelay: 100
      });
    }
  }, []);

  // Initialize - load from backend
  useEffect(() => {
    let mounted = true;

    const initialize = async () => {
      try {
        const { assets, folders } = await host.getInitialState();

        if (!mounted) return;

        // Populate asset map
        assetMapRef.current.clear();
        assets.forEach(a => {
          AssetFilter.attachSearchHaystack(a);
          assetMapRef.current.set(a.id, a);
        });

        setState(prev => ({
          ...prev,
          assets,
          folders,
          indexingProgress: aggregateIndexingProgress(folders),
          isLoading: false,
          error: null
        }));
      } catch (err) {
        if (!mounted) return;

        const errorMsg = err instanceof Error ? err.message : 'Failed to load assets';
        setState(prev => ({
          ...prev,
          isLoading: false,
          error: errorMsg
        }));
      }
    };

    initialize();

    return () => {
      mounted = false;
    };
  }, [host]);

  // Subscribe to asset batch updates
  useEffect(() => {
    const unsubscribeBatch = host.onAssetBatch((newAssets) => {
      if (!newAssets || newAssets.length === 0) return;

      // Check which are new vs updates. Skip a folder that was just unmounted —
      // native scan chunks can still arrive after the UI has detached it.
      const genuinelyNew: Asset[] = [];
      for (const asset of newAssets) {
        if (!jobLog.isPathActive(asset.path, asset.dirPath)) continue;
        AssetFilter.attachSearchHaystack(asset);
        const existing = assetMapRef.current.get(asset.id);
        if (!existing) {
          genuinelyNew.push(asset);
          assetMapRef.current.set(asset.id, asset);
        } else {
          Object.assign(existing, asset);
          AssetFilter.attachSearchHaystack(existing);
        }
      }

      if (genuinelyNew.length > 0) {
        batchProcessorRef.current?.enqueueBatch(genuinelyNew);
      } else {
        // Trigger re-render for updates
        setState(prev => ({ ...prev, assets: [...prev.assets] }));
      }
    });

    return () => unsubscribeBatch();
  }, [host]);

  // Subscribe to asset updates (metadata changes, thumbnails)
  useEffect(() => {
    const unsubscribeUpdates = host.onAssetUpdates((updates) => {
      let changed = false;

      for (const update of updates) {
        const asset = assetMapRef.current.get(update.id);
        if (asset) {
          const { metadata, ...rest } = update;
          Object.assign(asset, rest);
          if (metadata) {
            asset.metadata = { ...(asset.metadata || {}), ...metadata };
          }
          AssetFilter.attachSearchHaystack(asset);
          changed = true;
        }
      }

      if (changed) {
        setState(prev => ({ ...prev, assets: [...prev.assets] }));
      }
    });

    return () => unsubscribeUpdates();
  }, [host]);

  // Subscribe to asset removal
  useEffect(() => {
    const unsubscribeRemoved = host.onAssetRemoved((removedId) => {
      const asset = assetMapRef.current.get(removedId);
      if (asset) {
        assetMapRef.current.delete(removedId);
        setState(prev => ({
          ...prev,
          assets: prev.assets.filter(a => a.id !== removedId)
        }));
      }
    });

    return () => unsubscribeRemoved();
  }, [host]);

  // Subscribe to indexing progress
  //
  // This is also the only place a folder's own `status` field gets updated after the
  // initial optimistic 'scanning' set from a rescan button click — previously this
  // handler only touched the single global `indexingProgress` object, so an individual
  // folder's sidebar badge never learned the scan had actually finished and was stuck
  // showing "Scanning" until the app was restarted (which re-fetches folders fresh).
  useEffect(() => {
    const unsubscribeProgress = host.onIndexingProgress((progress) => {
      setState(prev => {
        let folders = prev.folders;
        if (progress.folderPath && progress.isIndexing) {
          const normTarget = AssetFilter.canonicalPath(progress.folderPath);
          folders = folders.map(f => {
            if (AssetFilter.canonicalPath(f.path) !== normTarget) return f;
            const totalDirs = progress.totalDirs ?? f.totalDirs;
            const scannedDirs = progress.scannedDirs ?? f.scannedDirs;
            return {
              ...f,
              status: 'scanning' as const,
              totalDirs,
              scannedDirs,
              scanProgress: totalDirs && totalDirs > 0
                ? Math.min(99, Math.floor(((scannedDirs || 0) / totalDirs) * 100))
                : f.scanProgress
            };
          });
        } else if (progress.folderPath && !progress.isIndexing && progress.phase === 'idle') {
          const normTarget = AssetFilter.canonicalPath(progress.folderPath);
          folders = folders.map(f =>
            AssetFilter.canonicalPath(f.path) === normTarget
              ? {
                  ...f,
                  status: 'idle' as const,
                  assetCount: typeof progress.totalFound === 'number' ? progress.totalFound : f.assetCount,
                  totalDirs: progress.totalDirs ?? f.totalDirs,
                  scannedDirs: progress.totalDirs ?? f.totalDirs,
                  scanProgress: 100
                }
              : f
          );
          jobLog.completeDiscovery(progress.folderPath);
        }
        // Progress is emitted per mounted root. A terminal update for root A
        // must not clear the library-wide indicator while root B is scanning.
        const hasActiveScan = folders.some(f => f.status === 'scanning');
        return {
          ...prev,
          folders,
          indexingProgress: hasActiveScan
            ? (progress.isIndexing ? { ...progress, isIndexing: true } : aggregateIndexingProgress(folders))
            : { isIndexing: false, totalFound: 0, processed: 0, phase: 'idle' }
        };
      });
    });

    return () => unsubscribeProgress();
  }, [host]);

  // Subscribe to scan completion — the terminal signal that flips a specific folder's
  // status back out of 'scanning' (see note above; this is the fix for folders getting
  // permanently stuck showing "Scanning" in the sidebar).
  useEffect(() => {
    const unsubscribeScanComplete = host.onScanComplete?.((data) => {
      if (data?.folderPath) jobLog.completeDiscovery(data.folderPath);
      setState(prev => {
        let folders = prev.folders;
        if (data?.folderPath) {
          const normTarget = AssetFilter.canonicalPath(data.folderPath);
          folders = folders.map(f =>
            AssetFilter.canonicalPath(f.path) === normTarget
              ? {
                  ...f,
                  status: 'idle' as const,
                  assetCount: typeof data.totalFound === 'number' ? data.totalFound : f.assetCount,
                  scanProgress: 100
                }
              : f
          );
        }
        const hasActiveScan = folders.some(f => f.status === 'scanning');
        return {
          ...prev,
          folders,
          indexingProgress: {
            ...(hasActiveScan ? aggregateIndexingProgress(folders) : { isIndexing: false, totalFound: 0, processed: 0, phase: 'idle' })
          }
        };
      });
    });

    return () => unsubscribeScanComplete?.();
  }, [host]);

  // The host owns cancellation/recovery. Keep the durable folder state and the
  // visible discovery operation in lockstep instead of inferring interruption
  // from a generic "not indexing" progress event.
  useEffect(() => {
    const unsubscribeScanInterrupted = host.onScanInterrupted?.((data) => {
      if (!data?.folderPath) return;
      jobLog.interruptDiscovery(data.folderPath, data.reason);
      setState(prev => {
        const target = AssetFilter.canonicalPath(data.folderPath);
        const folders = prev.folders.map(f =>
          AssetFilter.canonicalPath(f.path) === target
            ? { ...f, status: 'interrupted' as const }
            : f
        );
        const hasActiveScan = folders.some(f => f.status === 'scanning');
        return {
          ...prev,
          folders,
          indexingProgress: {
            ...(hasActiveScan ? aggregateIndexingProgress(folders) : { isIndexing: false, totalFound: 0, processed: 0, phase: 'idle' })
          }
        };
      });
    });

    return () => unsubscribeScanInterrupted?.();
  }, [host]);

  const addAssets = useCallback((newAssets: Asset[]) => {
    for (const asset of newAssets) {
      AssetFilter.attachSearchHaystack(asset);
      assetMapRef.current.set(asset.id, asset);
    }
    setState(prev => ({
      ...prev,
      assets: [...prev.assets, ...newAssets]
    }));
  }, []);

  const updateAsset = useCallback((id: string, updates: Partial<Asset>) => {
    const asset = assetMapRef.current.get(id);
    if (asset) {
      const { metadata, ...rest } = updates;
      Object.assign(asset, rest);
      if (metadata) {
        asset.metadata = { ...(asset.metadata || {}), ...metadata };
      }
      if (updates.name !== undefined || updates.path !== undefined || updates.extension !== undefined) {
        AssetFilter.attachSearchHaystack(asset);
      }
      setState(prev => ({ ...prev, assets: [...prev.assets] }));
    }
  }, []);

  const replaceAsset = useCallback((oldId: string, updatedAsset: Asset) => {
    AssetFilter.attachSearchHaystack(updatedAsset);
    assetMapRef.current.delete(oldId);
    assetMapRef.current.set(updatedAsset.id, updatedAsset);
    setState(prev => ({
      ...prev,
      assets: prev.assets.map(a => (a.id === oldId ? updatedAsset : a))
    }));
  }, []);

  const removeAsset = useCallback((id: string) => {
    assetMapRef.current.delete(id);
    setState(prev => ({
      ...prev,
      assets: prev.assets.filter(a => a.id !== id)
    }));
  }, []);

  const removeAssetsInFolder = useCallback((folderPath: string) => {
    batchProcessorRef.current?.retain((asset) => !AssetFilter.assetBelongsToFolder(asset, folderPath));
    setState(prev => {
      const next: Asset[] = [];
      for (const asset of prev.assets) {
        if (AssetFilter.assetBelongsToFolder(asset, folderPath) || !jobLog.isPathActive(asset.path, asset.dirPath)) {
          assetMapRef.current.delete(asset.id);
        } else {
          next.push(asset);
        }
      }
      return { ...prev, assets: next };
    });
  }, []);

  const addFolder = useCallback((folder: LibraryFolder) => {
    setState(prev => {
      const existing = prev.folders.find(f => f.id === folder.id);
      if (existing) {
        return {
          ...prev,
          folders: prev.folders.map(f => f.id === folder.id ? folder : f)
        };
      }
      return {
        ...prev,
        folders: [...prev.folders, folder]
      };
    });
  }, []);

  const removeFolder = useCallback((folderId: string) => {
    setState(prev => {
      const nextFolders = prev.folders.filter(f => f.id !== folderId);
      return {
        ...prev,
        folders: nextFolders,
        indexingProgress: aggregateIndexingProgress(nextFolders)
      };
    });
  }, []);

  const resetLibrary = useCallback(() => {
    assetMapRef.current.clear();
    batchProcessorRef.current?.clear();
    setState(prev => ({
      ...prev,
      assets: [],
      folders: [],
      indexingProgress: {
        isIndexing: false,
        totalFound: 0,
        processed: 0,
        phase: 'idle'
      }
    }));
  }, []);

  return {
    ...state,
    addAssets,
    updateAsset,
    replaceAsset,
    removeAsset,
    removeAssetsInFolder,
    addFolder,
    removeFolder,
    resetLibrary
  };
}
