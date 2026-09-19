import type { AssetAPI } from '../types/nativeApi';
import { createTauriAssetAPI } from './tauriAssetAPI';

/**
 * Typed accessor for the native host bridge (`window.assetAPI`).
 *
 * Lazily installs the Tauri invoke/listen shim on first access so module-level
 * callers (the host bridge constructed when App.tsx loads) still see a live API.
 */
export function getAssetAPI(): AssetAPI | undefined {
  // Explorer previews run the same React components in a standalone WebView2
  // owned by the COM handler, not in a Tauri window.  Do not lazily create a
  // Tauri invoke shim there: media/image plugins use the absence of the host
  // API to keep their direct virtual-host URL, while the native app continues
  // to get the full bridge below.
  const explorer = (window as unknown as { __NEXUS_EXPLORER_PREVIEW__?: unknown }).__NEXUS_EXPLORER_PREVIEW__;
  if (explorer) return undefined;
  if (!window.assetAPI) {
    try {
      window.assetAPI = createTauriAssetAPI();
    } catch {
      return undefined;
    }
  }
  return window.assetAPI;
}
