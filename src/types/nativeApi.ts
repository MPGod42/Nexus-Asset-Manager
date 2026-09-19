/** Host IPC surface. Implemented by the Tauri backend via window.assetAPI. */

export interface HfModelFile {
  name: string;
  size: number;
  remotePath?: string;
}

export interface HfCompatibleModel {
  repo: string;
  name: string;
  description: string;
  architecture?: string;
  pipelineTag?: string;
  downloads: number;
  likes: number;
  quant?: string;
  weights: HfModelFile;
  mmproj: HfModelFile;
  files?: HfModelFile[];
  totalSizeBytes: number;
  warnings: string[];
}

export interface HfModelValidation {
  success: boolean;
  compatible?: boolean;
  repo: string;
  modelName?: string;
  description?: string;
  architecture?: string;
  pipelineTag?: string;
  downloads?: number;
  likes?: number;
  quant?: string;
  weights?: HfModelFile;
  mmproj?: HfModelFile;
  totalSizeBytes: number;
  filesCount: number;
  warnings?: string[];
  error?: string;
}

export interface AssetAPI {
  toggleDevTools: () => Promise<boolean>;
  openDevTools: () => Promise<boolean>;

  openFolderDialog: () => Promise<string | null>;
  scanFolder: (folderPath: string, forceRescan?: boolean) => Promise<{ success: boolean; folderPath: string; count?: number; error?: string }>;
  resumeScan: (folderPath: string) => Promise<boolean>;
  cancelScan: (folderPath?: string) => Promise<void>;
  watchFolder: (folderPath: string) => Promise<boolean>;
  unwatchFolder: (folderPath: string) => Promise<boolean>;
  removeFolder: (folderIdOrPath: string) => Promise<boolean>;
  checkFolderConflict: (folderPath: string) => Promise<{ type: string; existingPath: string; existingName?: string; message: string } | null>;
  getQueueStats: () => Promise<{ queued: number; processing: number; completed: number; failed: number }>;
  getSyncPaused: () => Promise<boolean>;
  setSyncPaused: (paused: boolean) => Promise<boolean>;

  startDrag: (fileOrFiles: string | string[], iconUrl?: string) => void;
  openInExplorer: (filePath: string) => Promise<void>;
  openExternal: (filePath: string) => Promise<void>;
  openNative: (filePath: string) => Promise<{ success: boolean; error?: string }>;
  openWith: (filePath: string) => Promise<boolean>;
  getFileStats: (filePath: string) => Promise<{ size: number; modifiedAt: number; createdAt: number } | null>;
  renameAsset: (assetId: string, newName: string) => Promise<{ success: boolean; oldId?: string; newAsset?: any; error?: string; autoRenamed?: boolean; originalRequestedName?: string }>;
  deleteAsset: (assetId: string) => Promise<{ success: boolean; error?: string }>;
  saveAssetMetadata: (assetId: string, metadata: any) => Promise<boolean>;
  saveThumbnail: (assetId: string, base64Data: string, isCustom?: boolean) => Promise<string | null>;
  generateVideoThumbnail: (assetId: string, filePath: string) => Promise<string | null>;
  generateImageThumbnail: (assetId: string, filePath: string) => Promise<string | null>;
  generateAudioThumbnail: (assetId: string, filePath: string) => Promise<string | null>;
  generateModelThumbnail: (assetId: string, filePath: string) => Promise<string | null>;
  generateModelThumbnailAngles: (filePath: string, size?: number) => Promise<{
    screenshots: string[];
    profile: {
      size: { x: number; y: number; z: number };
      radius: number;
      meshCount: number;
      vertexCount: number;
      dominantColor: { r: number; g: number; b: number };
      isMetallic: boolean;
      isFlat: boolean;
      isTall: boolean;
      isElongated: boolean;
      isCubic: boolean;
      internalMeshTags: string[];
    };
  }>;
  getPlayableMediaUrl: (filePath: string, forceTranscode?: boolean) => Promise<string>;
  getPreviewImageUrl: (filePath: string) => Promise<string>;
  invalidateThumbnail: (assetId: string) => Promise<boolean>;
  markThumbnailError: (assetId: string) => Promise<boolean>;

  viewport3dAttach: () => Promise<boolean>;
  viewport3dDetach: () => Promise<boolean>;
  viewport3dSetBounds: (rect: { x: number; y: number; w: number; h: number }) => Promise<boolean>;
  viewport3dLoad: (path: string) => Promise<{
    triangles: number;
    vertices: number;
    meshCount: number;
    boundsX: number;
    boundsY: number;
    boundsZ: number;
    radius: number;
    label: string;
    error?: string | null;
  }>;
  viewport3dSetShading: (mode: string) => Promise<boolean>;
  viewport3dSetLighting: (preset: string) => Promise<boolean>;
  viewport3dSetGrid: (show: boolean) => Promise<boolean>;
  viewport3dSetAutoRotate: (enabled: boolean) => Promise<boolean>;
  viewport3dResetCamera: () => Promise<boolean>;
  viewport3dSnapshot: () => Promise<string>;

  getInitialState: () => Promise<{ assets: any[]; folders: any[] }>;
  getMountedFolders: () => Promise<any[]>;
  saveMountedFolders: (folders: any[]) => Promise<boolean>;
  clearDatabase: () => Promise<boolean>;
  getAppDataPath: () => Promise<string>;

  aiGetModelStatus: (modelId?: string) => Promise<{
    status: 'not_downloaded' | 'downloading' | 'downloaded' | 'corrupted' | 'error';
    downloadedBytes: number;
    totalBytes: number;
    diskSize: number;
    diskSizeFormatted: string;
    modelId: string;
    modelName: string;
    missingFiles: string[];
  }>;
  aiStartDownload: (modelId?: string) => Promise<{ success: boolean; error?: string }>;
  aiCancelDownload: () => Promise<boolean>;
  aiDeleteModel: (modelId?: string) => Promise<{ success: boolean; freedBytes: number; error?: string }>;
  aiSetModel: (modelId: string) => Promise<any>;
  aiGetAvailableModels: () => Promise<any[]>;
  aiGetSystemStats: (device?: 'gpu' | 'cpu') => Promise<{
    device: 'gpu' | 'cpu';
    deviceName: string;
    usagePercent: number;
    memoryUsedGB: number;
    memoryTotalGB: number;
    memoryPercent: number;
    isSimulated?: boolean;
  }>;
  aiLoadModel: () => Promise<boolean>;
  aiUnloadModel: () => Promise<boolean>;
  aiInferVision: (payload: {
    images?: string[];
    imagePaths?: string[];
    assetId?: string;
    assetInfo?: { name?: string; extension?: string; path?: string };
    model?: string;
    namingCase?: string;
    prompt?: string;
    device?: 'gpu' | 'cpu';
    mode?: 'name' | 'tags';
    allowRenderFallback?: boolean;
  }) => Promise<{ suggestions: string[]; model: string; error?: string }>;
  aiGetErrorLog: () => Promise<string[]>;
  aiClearErrorLog: () => Promise<boolean>;
  aiOpenModelsDirectory: () => Promise<boolean>;
  aiAddCustomModel: (payload: { name: string; repo: string; description?: string; specs?: string }) => Promise<{ success: boolean; model?: any; error?: string }>;
  aiRemoveCustomModel: (modelId: string) => Promise<{ success: boolean; error?: string }>;
  aiValidateModelRepo: (repo: string) => Promise<HfModelValidation>;
  aiSearchHfModels: (query: string) => Promise<{ success: boolean; models: HfCompatibleModel[]; error?: string }>;

  onAiDownloadProgress: (
    callback: (progress: {
      status: string;
      percent: number;
      downloadedBytes: number;
      totalBytes: number;
      speedMBps: number;
      currentFile?: string;
    }) => void
  ) => () => void;
  onAiRuntimeDownloadProgress: (
    callback: (progress: { device: 'cpu' | 'gpu'; percent: number }) => void
  ) => () => void;
  onAssetBatch: (callback: (assets: any[]) => void) => () => void;
  onAssetUpdates: (
    callback: (
      updates: Array<{
        id: string;
        size: number;
        modifiedAt: number;
        createdAt: number;
        thumbnailStatus?: 'pending' | 'generating' | 'ready' | 'error' | 'none';
        thumbnailUrl?: string;
      }>
    ) => void
  ) => () => void;
  onAssetRemoved: (callback: (assetId: string) => void) => () => void;
  onIndexingProgress: (callback: (progress: any) => void) => () => void;
  onScanComplete: (callback: (data: { folderPath: string; totalFound: number; checkedDirs?: number; changedDirs?: number; isUsnUnchanged?: boolean }) => void) => () => void;
  onScanInterrupted: (callback: (data: { folderPath: string; reason?: string }) => void) => () => void;
  onFileWatcherEvent: (callback: (event: { type: 'add' | 'change' | 'unlink'; path: string }) => void) => () => void;

  getAllowInternetPreviews: () => Promise<boolean>;
  setAllowInternetPreviews: (enabled: boolean) => Promise<boolean>;
  getExplorerPreviewExtensions: () => Promise<Array<{ extension: string; enabled: boolean; explorerSupported: boolean }>>;
  setExplorerPreviewExtensions: (enabledExtensions: string[]) => Promise<Array<{ extension: string; enabled: boolean; explorerSupported: boolean }>>;
}

declare global {
  interface Window {
    assetAPI?: AssetAPI;
  }
}
