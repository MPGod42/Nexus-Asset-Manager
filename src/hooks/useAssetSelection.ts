import { useState, useCallback, useMemo } from 'react';
import { Asset } from '../types/asset';

export interface SelectionState {
  selectedAssetId: string | null;
  selectedAssetIds: Set<string>;
  selectedAsset: Asset | null;
  selectedAssets: Asset[];
  selectedCount: number;
}

export interface SelectionActions {
  selectAsset: (asset: Asset | null, e?: React.MouseEvent, allAssets?: Asset[]) => void;
  selectAssetById: (id: string | null) => void;
  setSelectedAssetIds: (ids: string[] | Set<string>) => void;
  selectAll: (assets: Asset[]) => void;
  clearSelection: () => void;
  handleContextMenuSelect: (asset: Asset) => void;
}

/**
 * Hook for managing single and multiple asset selection (Ctrl+Click, Shift+Click, Ctrl+A)
 */
export function useAssetSelection(): SelectionState & SelectionActions & { setAssets: (assets: Asset[]) => void } {
  const [selectedAssetIds, setSelectedAssetIdsState] = useState<Set<string>>(new Set());
  const [lastSelectedId, setLastSelectedId] = useState<string | null>(null);
  const [assets, setAssetsState] = useState<Asset[]>([]);

  // Keep the internal asset list in sync AND prune any selected ids that no longer
  // exist (e.g. the file was deleted/removed externally, or a rescan dropped it) —
  // otherwise selectedCount (a raw Set.size) drifts from selectedAssets/selectedAsset
  // (which are already correctly filtered against the live list), and callers like
  // StatusBar end up showing a selection count for items that no longer exist.
  const setAssets = useCallback((items: Asset[]) => {
    setAssetsState(items);

    const validIds = new Set(items.map(a => a.id));

    setSelectedAssetIdsState(prev => {
      if (prev.size === 0) return prev;
      let changed = false;
      const next = new Set<string>();
      for (const id of prev) {
        if (validIds.has(id)) {
          next.add(id);
        } else {
          changed = true;
        }
      }
      return changed ? next : prev;
    });

    setLastSelectedId(prev => (prev && !validIds.has(prev) ? null : prev));
  }, []);

  // Find all selected assets
  const selectedAssets = useMemo(() => {
    if (selectedAssetIds.size === 0) return [];
    return assets.filter(a => selectedAssetIds.has(a.id));
  }, [assets, selectedAssetIds]);

  // Lead / active selected asset (last selected or first in selection)
  const selectedAsset = useMemo(() => {
    if (lastSelectedId && selectedAssetIds.has(lastSelectedId)) {
      return assets.find(a => a.id === lastSelectedId) || null;
    }
    if (selectedAssetIds.size > 0) {
      const firstId = selectedAssetIds.values().next().value;
      return assets.find(a => a.id === firstId) || null;
    }
    return null;
  }, [assets, selectedAssetIds, lastSelectedId]);

  const selectedAssetId = selectedAsset?.id || null;

  const selectAsset = useCallback((asset: Asset | null, e?: React.MouseEvent, allAssets?: Asset[]) => {
    if (!asset) {
      setSelectedAssetIdsState(new Set());
      setLastSelectedId(null);
      return;
    }

    const currentList = allAssets && allAssets.length > 0 ? allAssets : assets;

    // Shift + Click: Select Range
    if (e && e.shiftKey) {
      if (lastSelectedId && currentList.length > 0) {
        const lastIdx = currentList.findIndex(a => a.id === lastSelectedId);
        const currIdx = currentList.findIndex(a => a.id === asset.id);

        if (lastIdx !== -1 && currIdx !== -1) {
          const start = Math.min(lastIdx, currIdx);
          const end = Math.max(lastIdx, currIdx);
          const rangeIds = currentList.slice(start, end + 1).map(a => a.id);

          if (e.ctrlKey || e.metaKey) {
            // Shift + Ctrl: Add range to existing selection
            setSelectedAssetIdsState(prev => {
              const next = new Set(prev);
              rangeIds.forEach(id => next.add(id));
              return next;
            });
          } else {
            // Shift only: Replace selection with range
            setSelectedAssetIdsState(new Set(rangeIds));
          }
          return;
        }
      }
    }

    // Ctrl / Cmd + Click: Toggle item in/out of selection
    if (e && (e.ctrlKey || e.metaKey)) {
      setSelectedAssetIdsState(prev => {
        const next = new Set(prev);
        if (next.has(asset.id)) {
          next.delete(asset.id);
        } else {
          next.add(asset.id);
        }
        return next;
      });
      setLastSelectedId(asset.id);
      return;
    }

    // Normal Click: Single selection
    setSelectedAssetIdsState(new Set([asset.id]));
    setLastSelectedId(asset.id);
  }, [assets, lastSelectedId]);

  // Context Menu Selection: if right-clicked item is part of multi-selection, preserve it!
  const handleContextMenuSelect = useCallback((asset: Asset) => {
    setSelectedAssetIdsState(prev => {
      if (prev.has(asset.id)) {
        return prev;
      }
      return new Set([asset.id]);
    });
    setLastSelectedId(asset.id);
  }, []);

  const selectAssetById = useCallback((id: string | null) => {
    if (!id) {
      setSelectedAssetIdsState(new Set());
      setLastSelectedId(null);
    } else {
      setSelectedAssetIdsState(new Set([id]));
      setLastSelectedId(id);
    }
  }, []);

  const setSelectedAssetIds = useCallback((ids: string[] | Set<string>) => {
    const nextSet = new Set(ids);
    setSelectedAssetIdsState(nextSet);
    if (nextSet.size === 0) {
      setLastSelectedId(null);
    } else if (!lastSelectedId || !nextSet.has(lastSelectedId)) {
      setLastSelectedId(nextSet.values().next().value || null);
    }
  }, [lastSelectedId]);

  const selectAll = useCallback((items: Asset[]) => {
    const allIds = items.map(a => a.id);
    setSelectedAssetIdsState(new Set(allIds));
    if (items.length > 0) {
      setLastSelectedId(items[0].id);
    }
  }, []);

  const clearSelection = useCallback(() => {
    setSelectedAssetIdsState(new Set());
    setLastSelectedId(null);
  }, []);

  return {
    selectedAssetId,
    selectedAssetIds,
    selectedAsset,
    selectedAssets,
    selectedCount: selectedAssetIds.size,
    selectAsset,
    selectAssetById,
    setSelectedAssetIds,
    selectAll,
    clearSelection,
    handleContextMenuSelect,
    setAssets
  };
}
