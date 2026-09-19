import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { AssetAPI } from '../types/nativeApi';

function subscribe<T>(event: string, callback: (payload: T) => void): () => void {
  let unlisten: UnlistenFn | undefined;
  let cancelled = false;
  listen<T>(event, (e) => callback(e.payload)).then((fn) => {
    if (cancelled) fn();
    else unlisten = fn;
  }).catch(() => {});
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

export function createTauriAssetAPI(): AssetAPI {
  return {
    toggleDevTools: () => invoke('toggle_devtools'),
    openDevTools: () => invoke('open_devtools'),

    openFolderDialog: () => invoke('dialog_open_folder'),
    scanFolder: (folderPath, forceRescan = false) =>
      invoke('library_scan_folder', { folderPath, forceRescan }),
    resumeScan: (folderPath) => invoke('library_resume_scan', { folderPath }),
    cancelScan: (folderPath) => invoke('library_cancel_scan', { folderPath: folderPath ?? null }),
    watchFolder: (folderPath) => invoke('library_watch_folder', { folderPath }),
    unwatchFolder: (folderPath) => invoke('library_unwatch_folder', { folderPath }),
    removeFolder: (folderIdOrPath) => invoke('library_remove_folder', { folderIdOrPath }),
    checkFolderConflict: (folderPath) => invoke('library_check_folder_conflict', { folderPath }),
    getQueueStats: () => invoke('library_get_queue_stats'),
    getSyncPaused: () => invoke('library_get_sync_paused'),
    setSyncPaused: (paused) => invoke('library_set_sync_paused', { paused }),

    startDrag: (fileOrFiles, iconUrl) => {
      invoke('asset_start_drag', { fileOrFiles, iconUrl: iconUrl ?? null }).catch(() => {});
    },
    openInExplorer: (filePath) => invoke('asset_open_in_explorer', { filePath }),
    openExternal: (filePath) => invoke('asset_open_external', { filePath }),
    openNative: (filePath) => invoke('asset_open_native', { filePath }),
    openWith: (filePath) => invoke('asset_open_with', { filePath }),
    getFileStats: (filePath) => invoke('asset_get_file_stats', { filePath }),
    renameAsset: (assetId, newName) => invoke('asset_rename', { assetId, newName }),
    deleteAsset: (assetId) => invoke('asset_delete', { assetId }),
    saveAssetMetadata: (assetId, metadata) => invoke('asset_save_metadata', { assetId, metadata }),
    saveThumbnail: (assetId, base64Data, isCustom = false) =>
      invoke('thumbnail_save', { assetId, base64Data, isCustom }),
    generateVideoThumbnail: (assetId, filePath) =>
      invoke('thumbnail_generate_video', { assetId, filePath }),
    generateImageThumbnail: (assetId, filePath) =>
      invoke('thumbnail_generate_image', { assetId, filePath }),
    generateAudioThumbnail: (assetId, filePath) =>
      invoke('thumbnail_generate_audio', { assetId, filePath }),
    generateModelThumbnail: (assetId, filePath) =>
      invoke('thumbnail_generate_model', { assetId, filePath }),
    generateModelThumbnailAngles: (filePath, size) =>
      invoke('thumbnail_generate_model_angles', { filePath, size: size ?? null }),
    getPlayableMediaUrl: (filePath, forceTranscode) =>
      invoke('media_get_playable_url', { filePath, forceTranscode: forceTranscode ?? false }),
    getPreviewImageUrl: (filePath) => invoke('media_get_preview_image_url', { filePath }),
    invalidateThumbnail: (assetId) => invoke('thumbnail_invalidate', { assetId }),
    markThumbnailError: (assetId) => invoke('thumbnail_mark_error', { assetId }),

    viewport3dAttach: () => invoke('viewport3d_attach'),
    viewport3dDetach: () => invoke('viewport3d_detach'),
    viewport3dSetBounds: (rect) => invoke('viewport3d_set_bounds', rect),
    viewport3dLoad: (path) => invoke('viewport3d_load', { path }),
    viewport3dSetShading: (mode) => invoke('viewport3d_set_shading', { mode }),
    viewport3dSetLighting: (preset) => invoke('viewport3d_set_lighting', { preset }),
    viewport3dSetGrid: (show) => invoke('viewport3d_set_grid', { show }),
    viewport3dSetAutoRotate: (enabled) => invoke('viewport3d_set_auto_rotate', { enabled }),
    viewport3dResetCamera: () => invoke('viewport3d_reset_camera'),
    viewport3dSnapshot: () => invoke('viewport3d_snapshot'),

    getInitialState: () => invoke('library_get_initial_state'),
    getMountedFolders: () => invoke('library_get_mounted_folders'),
    saveMountedFolders: (folders) => invoke('library_save_mounted_folders', { folders }),
    clearDatabase: () => invoke('library_clear_database'),
    getAppDataPath: () => invoke('app_get_data_path'),

    aiGetModelStatus: (modelId) => invoke('ai_get_model_status', { modelId: modelId ?? null }),
    aiStartDownload: (modelId) => invoke('ai_start_download', { modelId: modelId ?? null }),
    aiCancelDownload: () => invoke('ai_cancel_download'),
    aiDeleteModel: (modelId) => invoke('ai_delete_model', { modelId: modelId ?? null }),
    aiSetModel: (modelId) => invoke('ai_set_model', { modelId }),
    aiGetAvailableModels: () => invoke('ai_get_available_models'),
    aiGetSystemStats: (device = 'gpu') => invoke('ai_get_system_stats', { device }),
    aiLoadModel: () => invoke('ai_load_model'),
    aiUnloadModel: () => invoke('ai_unload_model'),
    aiInferVision: (payload) => invoke('ai_infer_vision', { payload }),
    aiGetErrorLog: () => invoke('ai_get_error_log'),
    aiClearErrorLog: () => invoke('ai_clear_error_log'),
    aiOpenModelsDirectory: () => invoke('ai_open_models_directory'),
    aiAddCustomModel: (payload) => invoke('ai_add_custom_model', { payload }),
    aiRemoveCustomModel: (modelId) => invoke('ai_remove_custom_model', { modelId }),
    aiValidateModelRepo: (repo) => invoke('ai_validate_model_repo', { repo }),
    aiSearchHfModels: (query) => invoke('ai_search_hf_models', { query }),

    onAiDownloadProgress: (callback) => subscribe('ai:downloadProgress', callback),
    onAiRuntimeDownloadProgress: (callback) => subscribe('ai:runtimeDownloadProgress', callback),
    onAssetBatch: (callback) => subscribe('asset:batch', callback),
    onAssetUpdates: (callback) => subscribe('asset:updates', callback),
    onAssetRemoved: (callback) => subscribe('asset:removed', callback),
    onIndexingProgress: (callback) => subscribe('indexing:progress', callback),
    onScanComplete: (callback) => subscribe('scan:complete', callback),
    onScanInterrupted: (callback) => subscribe('scan:interrupted', callback),
    onFileWatcherEvent: (callback) => subscribe('watcher:event', callback),

    getAllowInternetPreviews: () => invoke('explorer_preview_get_allow_internet'),
    setAllowInternetPreviews: (enabled) => invoke('explorer_preview_set_allow_internet', { enabled })
    ,getExplorerPreviewExtensions: () => invoke('explorer_preview_get_extensions')
    ,setExplorerPreviewExtensions: (enabledExtensions) => invoke('explorer_preview_set_extensions', { enabledExtensions })
  };
}

export function installNativeAssetAPI(): void {
  window.assetAPI = createTauriAssetAPI();
}
