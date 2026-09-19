import { useState, useMemo, useCallback, useEffect } from 'react';
import { Asset, FilterState, LibraryFolder, SortField, SortOrder } from '../types/asset';
import { AssetFilter } from '../domain/AssetFilter';
import { AssetSorter } from '../domain/AssetSorter';
import { IStorageAdapter } from '../lib/types';

export interface FilteringState {
  filterCriteria: FilterState;
  sortField: SortField;
  sortOrder: SortOrder;
  filteredAssets: Asset[];
}

interface FilteringActions {
  setFilterCriteria: (criteria: Partial<FilterState>) => void;
  setSortField: (field: SortField) => void;
  setSortOrder: (order: SortOrder) => void;
  resetFilters: () => void;
}

const DEFAULT_FILTER_STATE: FilterState = {
  searchQuery: '',
  categories: [],
  extensions: [],
  tags: [],
  minRating: 0,
  onlyFavorites: false
};

const DEFAULT_SORT = { field: 'createdAt' as SortField, order: 'desc' as SortOrder };

/**
 * Hook for managing asset filtering and sorting
 * Provides memoized filtered+sorted results
 */
export function useAssetFiltering(
  assets: Asset[],
  storage?: IStorageAdapter,
  folders: LibraryFolder[] = []
): FilteringState & FilteringActions {
  // Try to load persisted sort/filter settings
  const [filterCriteria, setFilterCriteriaState] = useState<FilterState>(() => {
    if (storage) {
      const saved = storage.get<Partial<FilterState>>('filter_criteria');
      if (saved) {
        return { ...DEFAULT_FILTER_STATE, ...saved };
      }
    }
    return DEFAULT_FILTER_STATE;
  });

  const [sortField, setSortFieldState] = useState<SortField>(() => {
    if (storage) {
      const saved = storage.get<SortField>('sort_field');
      if (saved) return saved;
    }
    return DEFAULT_SORT.field;
  });

  const [sortOrder, setSortOrderState] = useState<SortOrder>(() => {
    if (storage) {
      const saved = storage.get<SortOrder>('sort_order');
      if (saved) return saved;
    }
    return DEFAULT_SORT.order;
  });

  // Persist filter changes
  useEffect(() => {
    if (storage) {
      storage.set('filter_criteria', filterCriteria);
    }
  }, [filterCriteria, storage]);

  // Persist sort changes
  useEffect(() => {
    if (storage) {
      storage.set('sort_field', sortField);
      storage.set('sort_order', sortOrder);
    }
  }, [sortField, sortOrder, storage]);

  // Memoize filtered & sorted results
  const filteredAssets = useMemo(() => {
    let result = AssetFilter.apply(assets, filterCriteria, folders);
    result = AssetSorter.sort(result, sortField, sortOrder);
    return result;
  }, [assets, filterCriteria, sortField, sortOrder, folders]);

  const setFilterCriteria = useCallback((partial: Partial<FilterState>) => {
    setFilterCriteriaState(prev => ({
      ...prev,
      ...partial
    }));
  }, []);

  const setSortField = useCallback((field: SortField) => {
    setSortFieldState(field);
  }, []);

  const setSortOrder = useCallback((order: SortOrder) => {
    setSortOrderState(order);
  }, []);

  const resetFilters = useCallback(() => {
    setFilterCriteriaState(DEFAULT_FILTER_STATE);
    setSortFieldState(DEFAULT_SORT.field);
    setSortOrderState(DEFAULT_SORT.order);
  }, []);

  return {
    filterCriteria,
    sortField,
    sortOrder,
    filteredAssets,
    setFilterCriteria,
    setSortField,
    setSortOrder,
    resetFilters
  };
}
