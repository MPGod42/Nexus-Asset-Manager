import React, { useEffect, useState, useCallback, useRef, useMemo } from 'react';
import { getAssetAPI } from './lib/assetApi';
import { Asset, LibraryFolder } from './types/asset';

import { createHostBridge } from './lib/HostBridge';
import { createStorageAdapter } from './lib/StorageAdapter';
import {
  MIN_INSPECTOR_WIDTH,
  MIN_SIDEBAR_WIDTH,
  clamp,
  fitPaneWidths,
  maxInspectorWidth,
  maxSidebarWidth
} from './lib/paneLayout';

// Domain layer
import { AssetFilter } from './domain/AssetFilter';
import { AssetCategorizer } from './domain/AssetCategorizer';

// Application hooks
import { useAssetManager, useAssetFiltering, useUIState, useAssetSelection } from './hooks';

// Components
import { LibrarySidebar } from './components/LibrarySidebar';
import { UnifiedHeader } from './components/UnifiedHeader';
import { CenterToolbar } from './components/CenterToolbar';
import { VirtualizedAssetGrid } from './components/VirtualizedAssetGrid';
import { AssetInspector } from './components/AssetInspector';
import { StatusBar } from './components/StatusBar';
import { SettingsModal } from './components/SettingsModal';
import { AINameSuggestionModal } from './components/AINameSuggestionModal';
import { JobQueueModal } from './components/JobQueueModal';
import { assetNeedsThumbnail, thumbnailQueue } from './services/thumbnailService';
import { assetNeedsAutoTag, autoTagQueue, AUTO_TAG_SUPPORTED_CATEGORIES } from './services/autoTagService';
import { loadLocalAISettings } from './services/settingsService';
import { unloadAIVisionModel } from './services/aiVisionService';
import { nameQueue } from './services/nameQueue';
import { jobLog, type JobKindFilter } from './services/jobLog';

const hostBridge = createHostBridge();
const storage = createStorageAdapter('localStorage');

/** Root layout: host bridge + storage feed hooks, which feed presentational components. */
export const App: React.FC = () => {
  // Use custom hooks for state management
  const assetManager = useAssetManager(hostBridge);
  const filtering = useAssetFiltering(assetManager.assets, storage, assetManager.folders);
  const uiState = useUIState(storage);
  const selection = useAssetSelection();
  const [isSettingsOpen, setIsSettingsOpen] = useState(false);
  const [isAISuggestionsOpen, setIsAISuggestionsOpen] = useState(false);
  const [aiSuggestionAssets, setAiSuggestionAssets] = useState<Asset[]>([]);
  const [isJobsOpen, setIsJobsOpen] = useState(false);
  const [jobsInitialKind, setJobsInitialKind] = useState<JobKindFilter>('all');
  const [windowWidth, setWindowWidth] = useState(() => window.innerWidth);

  const handleOpenJobs = useCallback((kind: JobKindFilter = 'all') => {
    setJobsInitialKind(kind);
    setIsJobsOpen(true);
  }, []);

  useEffect(() => {
    const handleResize = () => setWindowWidth(window.innerWidth);
    window.addEventListener('resize', handleResize);
    return () => window.removeEventListener('resize', handleResize);
  }, []);

  // Stored pane widths are preferences; the fitted sizes always leave room for
  // the center grid so shrinking the window never hides a column.
  const paneWidths = useMemo(
    () => fitPaneWidths(windowWidth, uiState.sidebarWidth, uiState.inspectorWidth),
    [windowWidth, uiState.sidebarWidth, uiState.inspectorWidth]
  );

  const handleOpenAISuggestions = useCallback((assets: Asset[]) => {
    setAiSuggestionAssets(assets);
    setIsAISuggestionsOpen(true);
  }, []);

  const handleCloseAISuggestions = useCallback(() => {
    setIsAISuggestionsOpen(false);
    if (!nameQueue.hasPendingWork()) {
      unloadAIVisionModel().catch(() => {});
    }
  }, []);

  // Update selection when assets change
  useEffect(() => {
    selection.setAssets(assetManager.assets);
  }, [assetManager.assets, selection]);

  // Rebuild in-memory work queues from SQLite-backed asset state. Thumbnails
  // (3d / image / video / audio) and tags are persisted; the queues are not, so
  // a restart has to look at "still pending on disk/DB" rather than "id already seen".
  const queuedPendingThumbsRef = useRef(new Set<string>());
  const queuedPendingTagsRef = useRef(new Set<string>());
  useEffect(() => {
    const thumbs: Asset[] = [];
    const tags: Asset[] = [];
    const aiOn = loadLocalAISettings().enabled;
    for (const asset of assetManager.assets) {
      if (assetNeedsThumbnail(asset)) {
        if (!queuedPendingThumbsRef.current.has(asset.id)) {
          queuedPendingThumbsRef.current.add(asset.id);
          if (asset.thumbnailStatus === 'pending' && !asset.thumbnailUrl) {
            thumbnailQueue.invalidate(asset.id);
          }
          thumbs.push(asset);
        }
      } else {
        queuedPendingThumbsRef.current.delete(asset.id);
      }

      if (aiOn && assetNeedsAutoTag(asset)) {
        if (!queuedPendingTagsRef.current.has(asset.id)) {
          queuedPendingTagsRef.current.add(asset.id);
          tags.push(asset);
        }
      } else {
        queuedPendingTagsRef.current.delete(asset.id);
      }
    }
    if (thumbs.length > 0) thumbnailQueue.enqueueBatch(thumbs);
    if (tags.length > 0) autoTagQueue.enqueueBatch(tags);
  }, [assetManager.assets]);

  useEffect(() => {
    jobLog.setMountedFolders(assetManager.folders.map((f) => f.path));
    // Reconcile discovery jobs with authoritative folder statuses so stale
    // discovery rows or counts can never linger once folders go idle.
    const scanningPaths: string[] = [];
    for (const folder of assetManager.folders) {
      if (folder.status === 'scanning') {
        scanningPaths.push(folder.path);
        jobLog.syncDiscovery({
          isIndexing: true,
          folderPath: folder.path,
          totalFound: folder.assetCount,
          processed: folder.scannedDirs || 0,
          totalDirs: folder.totalDirs,
          scannedDirs: folder.scannedDirs,
          phase: 'scanning'
        });
      }
    }
    jobLog.reconcileDiscoveryFolders(scanningPaths);
  }, [assetManager.folders]);

  // Indexing progress is already in React state; mirror it into the job log so
  // discovery shows up next to thumbs/tags/names without a second event stream.
  useEffect(() => {
    jobLog.syncDiscovery(assetManager.indexingProgress);
  }, [assetManager.indexingProgress]);

  // Automatic background tagging writes tags directly into the Asset object (and
  // persists via its own saveAssetMetadata call) so it can run from a plain service
  // with no access to React state — this brings that mutation into real state so
  // anything showing the asset (the Inspector's Tags tab) actually re-renders.
  useEffect(() => {
    const handleTagsUpdated = (e: Event) => {
      const custom = e as CustomEvent<{ assetId: string; tags: string[] }>;
      if (custom.detail) {
        assetManager.updateAsset(custom.detail.assetId, { tags: custom.detail.tags });
      }
    };
    window.addEventListener('asset-tags-updated', handleTagsUpdated);
    return () => window.removeEventListener('asset-tags-updated', handleTagsUpdated);
  }, [assetManager]);

  useEffect(() => {
    const handleMetadataUpdated = (e: Event) => {
      const custom = e as CustomEvent<{ assetId: string; metadata: Asset['metadata'] }>;
      if (custom.detail) {
        assetManager.updateAsset(custom.detail.assetId, { metadata: custom.detail.metadata });
      }
    };
    window.addEventListener('asset-metadata-updated', handleMetadataUpdated);
    return () => window.removeEventListener('asset-metadata-updated', handleMetadataUpdated);
  }, [assetManager]);

  // Resizing handlers
  useEffect(() => {
    const handleMouseMove = (e: MouseEvent) => {
      if (uiState.isResizingSidebar) {
        const fitted = fitPaneWidths(window.innerWidth, uiState.sidebarWidth, uiState.inspectorWidth);
        const maxSb = maxSidebarWidth(window.innerWidth, fitted.inspectorWidth);
        uiState.setSidebarWidth(clamp(e.clientX, MIN_SIDEBAR_WIDTH, maxSb));
      }
      if (uiState.isResizingInspector) {
        const fitted = fitPaneWidths(window.innerWidth, uiState.sidebarWidth, uiState.inspectorWidth);
        const maxIns = maxInspectorWidth(window.innerWidth, fitted.sidebarWidth);
        uiState.setInspectorWidth(
          clamp(window.innerWidth - e.clientX, MIN_INSPECTOR_WIDTH, maxIns)
        );
      }
    };

    const handleMouseUp = () => {
      uiState.setIsResizingSidebar(false);
      uiState.setIsResizingInspector(false);
      document.body.classList.remove('is-resizing');
    };

    if (uiState.isResizingSidebar || uiState.isResizingInspector) {
      document.body.classList.add('is-resizing');
      window.addEventListener('mousemove', handleMouseMove);
      window.addEventListener('mouseup', handleMouseUp);
    }

    return () => {
      document.body.classList.remove('is-resizing');
      window.removeEventListener('mousemove', handleMouseMove);
      window.removeEventListener('mouseup', handleMouseUp);
    };
  }, [uiState.isResizingSidebar, uiState.isResizingInspector, uiState]);

  // Handlers
  const handleAddFolder = useCallback(async () => {
    const api = getAssetAPI();
    if (api) {
      const folderPath = await api.openFolderDialog();
      if (folderPath) {
        const folderName = folderPath.split(/[\\/]/).pop() || folderPath;

        const normTarget = folderPath.replace(/\\/g, '/').toLowerCase();
        const existing = assetManager.folders.find((f) => f.path.replace(/\\/g, '/').toLowerCase() === normTarget);

        // Reuse the existing folder's id when re-mounting an already-mounted path,
        // instead of minting a new id that `addFolder` (which dedupes by id) can't match.
        const effectiveFolder: LibraryFolder = existing
          ? { ...existing, status: 'scanning' }
          : {
              id: `folder-${Date.now()}`,
              name: folderName,
              path: folderPath,
              assetCount: 0,
              sizeBytes: 0,
              watch: true,
              status: 'scanning'
            };

        const nextFolders = existing
          ? assetManager.folders.map((f) => (f.id === existing.id ? effectiveFolder : f))
          : [...assetManager.folders, effectiveFolder];

        assetManager.addFolder(effectiveFolder);
        if (api?.saveMountedFolders) {
          await api.saveMountedFolders(nextFolders);
        }

        filtering.setFilterCriteria({
          folderId: effectiveFolder.id,
          categories: []
        });

        api.scanFolder(folderPath, true);
      }
    } else {
      const folderPath = prompt('Enter a directory path to mount (Demo Mode):', 'C:/Projects/GameAssets');
      if (folderPath) {
        const folderName = folderPath.split(/[\\/]/).pop() || folderPath;
        assetManager.addFolder({
          id: `folder-${Date.now()}`,
          name: folderName,
          path: folderPath,
          assetCount: 0,
          sizeBytes: 0,
          watch: true,
          status: 'idle'
        });
      }
    }
  }, [assetManager, filtering]);

  const handleRemoveFolder = useCallback((folderId: string) => {
    const folder = assetManager.folders.find((f) => f.id === folderId);
    if (folder) {
      const dropIds = new Set<string>();
      for (const asset of assetManager.assets) {
        if (AssetFilter.assetBelongsToFolder(asset, folder.path)) {
          dropIds.add(asset.id);
          queuedPendingThumbsRef.current.delete(asset.id);
          queuedPendingTagsRef.current.delete(asset.id);
        }
      }

      // Block this root before dropping so in-flight scan batches cannot re-queue work.
      jobLog.blockFolder(folder.path);
      thumbnailQueue.dropForFolder(folder.path, dropIds);
      autoTagQueue.dropForFolder(folder.path, dropIds);
      nameQueue.dropForFolder(folder.path, dropIds);
      jobLog.dropForFolder(folder.path, dropIds);

      const api = getAssetAPI();
      if (api?.removeFolder) {
        void api.removeFolder(folder.path).finally(() => {
          thumbnailQueue.dropForFolder(folder.path, dropIds);
          autoTagQueue.dropForFolder(folder.path, dropIds);
          nameQueue.dropForFolder(folder.path, dropIds);
          jobLog.dropForFolder(folder.path, dropIds);
        });
      } else if (api?.unwatchFolder) {
        api.unwatchFolder(folder.path);
      }

      assetManager.removeAssetsInFolder(folder.path);
      assetManager.removeFolder(folderId);

      if (filtering.filterCriteria.folderId === folderId) {
        filtering.setFilterCriteria({ folderId: undefined });
      }
    }
  }, [assetManager, filtering]);

  const handleRescanFolder = useCallback((folderPath: string) => {
    const api = getAssetAPI();
    if (api) {
      assetManager.folders.forEach((f) => {
        if (f.path === folderPath) {
          assetManager.addFolder({ ...f, status: 'scanning' });
        }
      });
      api.scanFolder(folderPath, true);
    }
  }, [assetManager]);

  const handleResumeFolder = useCallback((folderPath: string) => {
    const api = getAssetAPI();
    if (api?.resumeScan) {
      assetManager.folders.forEach((f) => {
        if (f.path === folderPath) {
          assetManager.addFolder({ ...f, status: 'scanning' });
        }
      });
      api.resumeScan(folderPath);
    } else {
      handleRescanFolder(folderPath);
    }
  }, [assetManager, handleRescanFolder]);

  const handleRescanAll = useCallback(() => {
    const api = getAssetAPI();
    if (api) {
      assetManager.folders.forEach((f) => {
        assetManager.addFolder({ ...f, status: 'scanning' });
      });
      assetManager.folders.forEach((f) => api.scanFolder(f.path, true));
    }
  }, [assetManager]);

  // This is deliberately an auto-sync policy, not a queue pause: it stops new
  // watcher/reconciliation work but lets a user-started or already-running scan finish.
  const [autoSyncEnabled, setAutoSyncEnabled] = useState(true);

  useEffect(() => {
    const api = getAssetAPI();
    if (api?.getSyncPaused) {
      api.getSyncPaused().then((paused: boolean) => setAutoSyncEnabled(!paused)).catch(() => {});
    }
  }, []);

  const handleToggleAutoSync = useCallback(() => {
    const api = getAssetAPI();
    const next = !autoSyncEnabled;
    setAutoSyncEnabled(next);
    if (api?.setSyncPaused) {
      api.setSyncPaused(!next).catch(() => setAutoSyncEnabled(!next));
    }
  }, [autoSyncEnabled]);

  const handleClearDatabase = useCallback(async () => {
    const api = getAssetAPI();
    queuedPendingThumbsRef.current.clear();
    queuedPendingTagsRef.current.clear();
    thumbnailQueue.dropAll();
    autoTagQueue.dropAll();
    nameQueue.dropAll();
    jobLog.dropAll();
    assetManager.resetLibrary();
    filtering.resetFilters();
    selection.clearSelection();
    if (api?.clearDatabase) {
      try {
        await api.clearDatabase();
      } catch (err) {
        console.error('Failed to clear database via API:', err);
      }
    }
  }, [assetManager, filtering, selection]);

  const [renamingAssetId, setRenamingAssetId] = useState<string | null>(null);

  const handleStartRename = useCallback((assetId: string) => {
    setRenamingAssetId(assetId);
  }, []);

  const handleCancelRename = useCallback(() => {
    setRenamingAssetId(null);
  }, []);

  const handleRenameAsset = useCallback(async (assetId: string, newName: string) => {
    setRenamingAssetId(null);
    const targetAsset = assetManager.assets.find((a) => a.id === assetId);
    if (!targetAsset || !newName.trim() || targetAsset.name === newName.trim()) {
      return;
    }

    const api = getAssetAPI();
    if (api?.renameAsset) {
      try {
        const res = await api.renameAsset(assetId, newName.trim());
        if (res.success && res.newAsset) {
          assetManager.replaceAsset(assetId, res.newAsset);
          if (selection.selectedAssetId === assetId) {
            selection.selectAsset(res.newAsset);
          }
          return {
            asset: res.newAsset,
            autoRenamed: Boolean(res.autoRenamed),
            originalRequestedName: res.originalRequestedName || newName.trim(),
            ...res.newAsset
          };
        } else if (res.error) {
          console.error(`Rename error for "${targetAsset.name}":`, res.error);
        }
      } catch (err: any) {
        console.error(`Rename failed:`, err);
      }
    } else {
      // Demo mode fallback
      const trimmed = newName.trim();
      const ext = trimmed.includes('.') ? '.' + trimmed.split('.').pop() : targetAsset.extension;
      const cat = AssetCategorizer.categorize(trimmed);
      const updated: Asset = {
        ...targetAsset,
        name: trimmed,
        extension: ext,
        category: cat
      };
      assetManager.replaceAsset(assetId, updated);
      if (selection.selectedAssetId === assetId) {
        selection.selectAsset(updated);
      }
      return updated;
    }
  }, [assetManager, selection]);

  const handleDeleteAssets = useCallback(async (targets: Asset[]) => {
    if (!targets || targets.length === 0) return;
    const count = targets.length;
    const confirmMsg = count === 1
      ? `Are you sure you want to move "${targets[0].name}" to the Recycle Bin?`
      : `Are you sure you want to move ${count} items to the Recycle Bin?`;

    if (!window.confirm(confirmMsg)) return;

    const api = getAssetAPI();
    let failCount = 0;

    for (const asset of targets) {
      if (api?.deleteAsset) {
        try {
          const res = await api.deleteAsset(asset.id);
          if (res.success) {
            assetManager.removeAsset(asset.id);
          } else {
            failCount++;
          }
        } catch (err) {
          failCount++;
        }
      } else {
        assetManager.removeAsset(asset.id);
      }
    }

    selection.clearSelection();

    if (failCount > 0) {
      alert(`Failed to delete ${failCount} of ${count} items.`);
    }
  }, [assetManager, selection]);

  const handleDeleteAsset = useCallback((asset: Asset) => {
    handleDeleteAssets([asset]);
  }, [handleDeleteAssets]);

  const handleToggleFavorite = useCallback((assetId: string, e: React.MouseEvent) => {
    e.stopPropagation();
    const asset = assetManager.assets.find((a) => a.id === assetId);
    if (asset) {
      const newFav = !asset.favorite;
      assetManager.updateAsset(assetId, { favorite: newFav });
      const api = getAssetAPI();
      if (api?.saveAssetMetadata) {
        api.saveAssetMetadata(assetId, { favorite: newFav });
      }
    }
  }, [assetManager]);

  const handleToggleFavoriteMulti = useCallback((assetIds: string[], e?: React.MouseEvent) => {
    e?.stopPropagation();
    if (!assetIds || assetIds.length === 0) return;
    const targetAssets = assetManager.assets.filter(a => assetIds.includes(a.id));
    if (targetAssets.length === 0) return;

    const allFavorited = targetAssets.every(a => a.favorite);
    const newFavStatus = !allFavorited;

    targetAssets.forEach(asset => {
      assetManager.updateAsset(asset.id, { favorite: newFavStatus });
      const api = getAssetAPI();
      if (api?.saveAssetMetadata) {
        api.saveAssetMetadata(asset.id, { favorite: newFavStatus });
      }
    });
  }, [assetManager]);

  const handleOpenNative = useCallback((asset: Asset) => {
    const api = getAssetAPI();
    if (api?.openNative) {
      api.openNative(asset.path);
    } else if (api?.openExternal) {
      api.openExternal(asset.path);
    }
  }, []);

  const handleOpenNativeAssets = useCallback((assetsToOpen: Asset[]) => {
    const api = getAssetAPI();
    assetsToOpen.forEach(asset => {
      if (api?.openNative) {
        api.openNative(asset.path);
      } else if (api?.openExternal) {
        api.openExternal(asset.path);
      }
    });
  }, []);

  const handleRegenerateThumbnails = useCallback(async (assetsToRegen: Asset[]) => {
    const api = getAssetAPI();
    for (const asset of assetsToRegen) {
      assetManager.updateAsset(asset.id, {
        thumbnailUrl: undefined,
        thumbnailStatus: 'pending',
        isCustomThumbnail: false
      });

      window.dispatchEvent(
        new CustomEvent('asset-thumbnail-invalidated', {
          detail: { assetId: asset.id }
        })
      );

      // Wipe the cached file before the worker starts so it cannot delete a
      // freshly written thumb. Don't let a native failure skip the queue.
      if (api?.invalidateThumbnail) {
        try {
          await Promise.race([
            api.invalidateThumbnail(asset.id),
            new Promise((_, reject) => setTimeout(() => reject(new Error('invalidate timed out')), 2000))
          ]);
        } catch {
          // Queue the regenerate anyway.
        }
      }

      thumbnailQueue.invalidate(asset.id);
      if (asset.category === '3d' || asset.category === 'video' || asset.category === 'image' || asset.category === 'audio') {
        thumbnailQueue.enqueue(asset, true);
      }
    }
  }, [assetManager]);

  // Mirrors handleRegenerateThumbnails above — one shared handler for both the
  // single-asset "Regenerate Tags" context menu entry and the multi-select/"Regenerate
  // All Tags" bulk actions. Optimistically clears tags so the UI shows the regenerate
  // is actually happening rather than silently keeping stale ones until the model
  // responds; autoTagQueue.regenerateTags[Batch] (via the asset-tags-updated event
  // listener above) fills the real result back in once inference completes.
  const handleRegenerateTags = useCallback((assetsToRegen: Asset[]) => {
    const taggable = assetsToRegen.filter((a) => AUTO_TAG_SUPPORTED_CATEGORIES.has(a.category));
    for (const asset of taggable) {
      asset.tags = [];
    }
    autoTagQueue.regenerateTagsBatch(taggable);
    if (taggable[0]) assetManager.updateAsset(taggable[0].id, { tags: [] });
  }, [assetManager]);

  const collectUntaggedTaggable = useCallback(() => {
    return assetManager.assets.filter(
      (a) =>
        AUTO_TAG_SUPPORTED_CATEGORIES.has(a.category) &&
        (!a.tags || a.tags.length === 0) &&
        !a.metadata?.custom?.autoTagAttempted
    );
  }, [assetManager]);

  const handleTagExistingAssets = useCallback(() => {
    autoTagQueue.enqueueExistingLibrary(collectUntaggedTaggable());
    autoTagQueue.wake();
  }, [collectUntaggedTaggable]);

  const handleSkipExistingTags = useCallback(() => {
    autoTagQueue.skipExisting(collectUntaggedTaggable());
  }, [collectUntaggedTaggable]);

  const handleCopyPaths = useCallback((assetsToCopy: Asset[]) => {
    if (assetsToCopy.length === 0) return;
    const pathStr = assetsToCopy
      .map(a => (a.path.includes(' ') ? `"${a.path}"` : a.path))
      .join(' ');
    navigator.clipboard.writeText(pathStr);
  }, []);

  // Global F2 (Rename), Delete (Recycle Bin), Ctrl+A (Select All), Escape (Deselect)
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      const activeTag = document.activeElement?.tagName.toLowerCase();
      if (activeTag === 'input' || activeTag === 'textarea') return;

      // Select All (Ctrl+A / Cmd+A)
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') {
        e.preventDefault();
        selection.selectAll(filtering.filteredAssets);
        return;
      }

      // Escape to clear selection
      if (e.key === 'Escape') {
        selection.clearSelection();
        return;
      }

      // F2 to rename single selected asset
      if (e.key === 'F2') {
        if (selection.selectedCount === 1 && selection.selectedAssetId) {
          e.preventDefault();
          setRenamingAssetId(selection.selectedAssetId);
        }
        return;
      }

      // Delete key to move selected assets to Recycle Bin
      if (e.key === 'Delete') {
        if (selection.selectedCount > 0) {
          e.preventDefault();
          handleDeleteAssets(selection.selectedAssets);
        }
        return;
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [selection, filtering.filteredAssets, handleDeleteAssets]);

  const handleUpdateAsset = useCallback((assetId: string, updates: Partial<Asset>) => {
    assetManager.updateAsset(assetId, updates);
    const api = getAssetAPI();
    if (api) {
      api.saveAssetMetadata(assetId, updates);
    }
  }, [assetManager]);

  const activeFolder = assetManager.folders.find(
    (f) => f.id === filtering.filterCriteria.folderId
  );

  if (assetManager.isLoading) {
    return (
      <div className="app-loading-screen">
        <div className="app-throbber" />
      </div>
    );
  }

  return (
    <div className="app-container">
      <UnifiedHeader
        filterState={filtering.filterCriteria}
        onFilterChange={(updates) => filtering.setFilterCriteria(updates)}
        onOpenSettings={() => setIsSettingsOpen(true)}
        totalAssetsCount={assetManager.assets.length}
        filteredCount={filtering.filteredAssets.length}
        activeFolderName={activeFolder?.name}
      />

      <div className="app-body">
        <LibrarySidebar
          folders={assetManager.folders}
          filterState={filtering.filterCriteria}
          onFilterChange={(updates) => filtering.setFilterCriteria(updates)}
          onAddFolder={handleAddFolder}
          onRemoveFolder={handleRemoveFolder}
          onRescanFolder={handleRescanFolder}
          onResumeFolder={handleResumeFolder}
          onRescanAll={handleRescanAll}
          onOpenDiscoveryJobs={() => handleOpenJobs('discovery')}
          isIndexing={assetManager.indexingProgress.isIndexing}
          autoSyncEnabled={autoSyncEnabled}
          onToggleAutoSync={handleToggleAutoSync}
          totalAssetsCount={assetManager.assets.length}
          categoryCounts={AssetFilter.countByCategory(assetManager.assets)}
          width={paneWidths.sidebarWidth}
        />

        <div
          className={`pane-resizer ${uiState.isResizingSidebar ? 'dragging' : ''}`}
          onMouseDown={() => uiState.setIsResizingSidebar(true)}
        />

        <main className="pane-center">
          <CenterToolbar
            viewMode={uiState.viewMode}
            onViewModeChange={uiState.setViewMode}
            sortField={filtering.sortField}
            onSortFieldChange={filtering.setSortField}
            sortOrder={filtering.sortOrder}
            onSortOrderChange={filtering.setSortOrder}
            cardSize={uiState.cardSize}
            onCardSizeChange={uiState.setCardSize}
            onAddFolder={handleAddFolder}
          />

          <VirtualizedAssetGrid
            assets={filtering.filteredAssets}
            selectedAssetId={selection.selectedAssetId}
            selectedAssetIds={selection.selectedAssetIds}
            selectedAssets={selection.selectedAssets}
            onSelectAsset={(asset, e) => selection.selectAsset(asset, e, filtering.filteredAssets)}
            onContextMenuSelect={selection.handleContextMenuSelect}
            onDoubleClick={handleOpenNative}
            onToggleFavorite={handleToggleFavorite}
            onToggleFavoriteMulti={handleToggleFavoriteMulti}
            onDeleteAsset={handleDeleteAsset}
            onDeleteAssets={handleDeleteAssets}
            onOpenNativeAssets={handleOpenNativeAssets}
            onRegenerateThumbnails={handleRegenerateThumbnails}
            onRegenerateTags={handleRegenerateTags}
            onCopyPaths={handleCopyPaths}
            onOpenAISuggestions={handleOpenAISuggestions}
            viewMode={uiState.viewMode}
            cardSize={uiState.cardSize}
            onAddFolder={handleAddFolder}
            sidebarWidth={paneWidths.sidebarWidth}
            inspectorWidth={paneWidths.inspectorWidth}
            renamingAssetId={renamingAssetId}
            onStartRename={handleStartRename}
            onCommitRename={handleRenameAsset}
            onCancelRename={handleCancelRename}
          />
        </main>

        <div
          className={`pane-resizer ${uiState.isResizingInspector ? 'dragging' : ''}`}
          onMouseDown={() => uiState.setIsResizingInspector(true)}
        />

        <AssetInspector
          asset={selection.selectedAsset}
          onUpdateAsset={handleUpdateAsset}
          renamingAssetId={renamingAssetId}
          onStartRename={handleStartRename}
          onCommitRename={handleRenameAsset}
          onCancelRename={handleCancelRename}
          onOpenAISuggestions={handleOpenAISuggestions}
          width={paneWidths.inspectorWidth}
        />
      </div>

      <StatusBar
        totalCount={assetManager.assets.length}
        filteredCount={filtering.filteredAssets.length}
        selectedAsset={selection.selectedAsset}
        selectedCount={selection.selectedCount}
        selectedAssets={selection.selectedAssets}
        indexingProgress={assetManager.indexingProgress}
        onOpenJobs={handleOpenJobs}
      />

      <SettingsModal
        isOpen={isSettingsOpen}
        onClose={() => setIsSettingsOpen(false)}
        totalAssetsCount={assetManager.assets.length}
        totalFoldersCount={assetManager.folders.length}
        onClearDatabase={handleClearDatabase}
        onRegenerateAllTags={() => handleRegenerateTags(assetManager.assets.filter((a) => AUTO_TAG_SUPPORTED_CATEGORIES.has(a.category)))}
        taggableAssetsCount={assetManager.assets.filter((a) => AUTO_TAG_SUPPORTED_CATEGORIES.has(a.category)).length}
        untaggedTaggableCount={collectUntaggedTaggable().length}
        onTagExistingAssets={handleTagExistingAssets}
        onSkipExistingTags={handleSkipExistingTags}
      />

      <JobQueueModal
        isOpen={isJobsOpen}
        onClose={() => setIsJobsOpen(false)}
        initialKind={jobsInitialKind}
      />

      {isAISuggestionsOpen && (
        <AINameSuggestionModal
          isOpen={isAISuggestionsOpen}
          onClose={handleCloseAISuggestions}
          assets={aiSuggestionAssets}
          namingCase={loadLocalAISettings().namingCase}
          executionDevice={loadLocalAISettings().executionDevice}
          onRenameAsset={handleRenameAsset}
        />
      )}
    </div>
  );
};

export default App;
