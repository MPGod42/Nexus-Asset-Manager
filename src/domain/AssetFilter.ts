import { Asset, AssetCategory, FilterState, LibraryFolder } from '../types/asset';

/**
 * Pure business logic for filtering assets
 * No side effects, no React, no external dependencies
 */
export class AssetFilter {
  /**
   * Normalize a filesystem path for cross-platform, case-insensitive comparison
   */
  static normalizePath(p: string): string {
    return (p || '').replace(/\\/g, '/').toLowerCase();
  }

  /** Slash-normalized, lowercased, collapsed slashes, no trailing slash — for folder identity. */
  static canonicalPath(p: string): string {
    const raw = AssetFilter.normalizePath(p).trim();
    if (!raw) return '';
    let out = '';
    let slash = false;
    for (const ch of raw) {
      if (ch === '/') {
        if (!slash) out += ch;
        slash = true;
      } else {
        out += ch;
        slash = false;
      }
    }
    return out.replace(/\/+$/, '');
  }

  /**
   * True when `assetPath` is the folder itself or a file/dir inside it.
   * Trailing slashes are ignored; `C:/Lib` does not match sibling `C:/Lib2`.
   */
  static isPathInsideFolder(assetPath: string, folderPath: string): boolean {
    const folder = AssetFilter.canonicalPath(folderPath);
    const asset = AssetFilter.canonicalPath(assetPath);
    if (!folder || !asset) return false;
    return asset === folder || asset.startsWith(`${folder}/`);
  }

  static assetBelongsToFolder(
    asset: { path?: string; dirPath?: string },
    folderPath: string
  ): boolean {
    if (asset.path && AssetFilter.isPathInsideFolder(asset.path, folderPath)) return true;
    if (asset.dirPath && AssetFilter.isPathInsideFolder(asset.dirPath, folderPath)) return true;
    return false;
  }

  /**
   * Precompute a lowercase search blob so filtering a large library does not
   * call toLowerCase on every asset for every keystroke.
   */
  static buildSearchHaystack(asset: Pick<Asset, 'name' | 'extension' | 'path'>): string {
    return `${asset.name || ''} ${asset.extension || ''} ${asset.path || ''}`.toLowerCase();
  }

  static attachSearchHaystack<T extends Asset>(asset: T): T {
    asset.searchHaystack = AssetFilter.buildSearchHaystack(asset);
    return asset;
  }

  /**
   * Apply all filter criteria to assets
   * Returns a new filtered array (immutable)
   *
   * `folders` is required to resolve `criteria.folderId` (an id) into the
   * folder's filesystem path, which is what assets are actually matched against.
   */
  static apply(assets: Asset[], criteria: FilterState, folders: LibraryFolder[] = []): Asset[] {
    const activeFolder = criteria.folderId
      ? folders.find(f => f.id === criteria.folderId)
      : undefined;
    // Require a trailing separator so "Foo" doesn't match a sibling folder "FooBar"
    const folderPrefix = activeFolder
      ? AssetFilter.normalizePath(activeFolder.path).replace(/\/$/, '') + '/'
      : undefined;

    const query = criteria.searchQuery ? criteria.searchQuery.toLowerCase() : '';

    return assets.filter(asset => {
      if (query) {
        const haystack = asset.searchHaystack || AssetFilter.buildSearchHaystack(asset);
        if (!haystack.includes(query)) {
          return false;
        }
      }

      // Category filter
      if (criteria.categories.length > 0) {
        if (!criteria.categories.includes(asset.category)) {
          return false;
        }
      }

      // Extension filter
      if (criteria.extensions.length > 0) {
        const ext = (asset.extension || '').toLowerCase();
        if (!criteria.extensions.includes(ext)) {
          return false;
        }
      }

      // Rating filter
      if (criteria.minRating > 0) {
        if ((asset.rating || 0) < criteria.minRating) {
          return false;
        }
      }

      // Favorites filter
      if (criteria.onlyFavorites) {
        if (!asset.favorite) {
          return false;
        }
      }

      // Color label filter
      if (criteria.colorLabel) {
        if (asset.colorLabel !== criteria.colorLabel) {
          return false;
        }
      }

      // Folder filter - match by path prefix
      if (folderPrefix) {
        if (!AssetFilter.normalizePath(asset.path).startsWith(folderPrefix)) {
          return false;
        }
      }

      return true;
    });
  }

  /**
   * Get all unique extensions from assets
   */
  static getUniqueExtensions(assets: Asset[]): string[] {
    const exts = new Set<string>();
    for (const asset of assets) {
      if (asset.extension) {
        exts.add(asset.extension.toLowerCase());
      }
    }
    return Array.from(exts).sort();
  }

  /**
   * Count assets by category
   */
  static countByCategory(assets: Asset[]): Record<AssetCategory, number> {
    const counts: Record<AssetCategory, number> = {
      '3d': 0,
      image: 0,
      audio: 0,
      video: 0,
      document: 0,
      font: 0,
      archive: 0,
      code: 0,
      other: 0
    };

    for (const asset of assets) {
      counts[asset.category]++;
    }

    return counts;
  }
}
