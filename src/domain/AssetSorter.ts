import { Asset, SortField, SortOrder } from '../types/asset';

/**
 * Pure business logic for sorting assets
 */
export class AssetSorter {
  /**
   * Sort assets by the specified field and order
   * Returns a new sorted array (immutable)
   */
  static sort(assets: Asset[], field: SortField, order: SortOrder): Asset[] {
    if (field === 'default') {
      return assets;
    }
    const sorted = assets.slice();

    sorted.sort((a, b) => {
      let comparison = 0;

      switch (field) {
        case 'name':
          comparison = (a.name || '').localeCompare(b.name || '');
          break;

        case 'size':
          comparison = (a.size || 0) - (b.size || 0);
          break;

        case 'modifiedAt':
          comparison = (a.modifiedAt || 0) - (b.modifiedAt || 0);
          break;

        case 'createdAt':
          comparison = (a.createdAt || 0) - (b.createdAt || 0);
          break;

        case 'category':
          comparison = a.category.localeCompare(b.category);
          break;

        case 'rating':
          comparison = (a.rating || 0) - (b.rating || 0);
          break;
      }

      return order === 'asc' ? comparison : -comparison;
    });

    return sorted;
  }

  /**
   * Get all sortable fields
   */
  static getSortableFields(): SortField[] {
    return ['default', 'name', 'size', 'modifiedAt', 'createdAt', 'category', 'rating'];
  }
}
