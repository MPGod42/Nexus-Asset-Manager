export type AssetCategory =
  | '3d'
  | 'image'
  | 'audio'
  | 'video'
  | 'document'
  | 'font'
  | 'archive'
  | 'code'
  | 'other';

export interface Asset3DMetadata {
  vertices?: number;
  triangles?: number;
  meshCount?: number;
  materialCount?: number;
  hasAnimations?: boolean;
  hasTextures?: boolean;
  format?: string;
  bounds?: {
    width: number;
    height: number;
    depth: number;
  };
}

export interface AssetImageMetadata {
  width?: number;
  height?: number;
  aspectRatio?: number;
  colorSpace?: string;
  hasAlpha?: boolean;
  dominantColor?: string;
  colorPalette?: string[];
  megapixels?: number;
  exif?: Record<string, string | number>;
}

export interface AssetDocumentMetadata {
  pageCount?: number;
  wordCount?: number;
  lineCount?: number;
  format?: string;
  snippet?: string;
}

export interface AssetAudioMetadata {
  duration?: number;
  bitrate?: number;
  sampleRate?: number;
  channels?: number;
  artist?: string;
  title?: string;
}

export interface AssetVideoMetadata {
  duration?: number;
  width?: number;
  height?: number;
  fps?: number;
  codec?: string;
}

export interface AssetFontMetadata {
  fontFamily?: string;
  fontStyle?: string;
  glyphCount?: number;
}

export interface AssetMetadata {
  model3D?: Asset3DMetadata;
  image?: AssetImageMetadata;
  document?: AssetDocumentMetadata;
  audio?: AssetAudioMetadata;
  video?: AssetVideoMetadata;
  font?: AssetFontMetadata;
  custom?: Record<string, any>;
}

export interface Asset {
  id: string;
  name: string;
  path: string;
  dirPath: string;
  extension: string;
  size: number;
  createdAt: number;
  modifiedAt: number;
  category: AssetCategory;
  thumbnailUrl?: string;
  thumbnailStatus: 'pending' | 'generating' | 'ready' | 'error' | 'none';
  thumbnailMtime?: number;
  isCustomThumbnail?: boolean;
  contentHash?: string;
  tags: string[];
  rating: number; // 0 - 5
  colorLabel?: 'none' | 'red' | 'orange' | 'yellow' | 'green' | 'blue' | 'purple';
  favorite: boolean;
  metadata?: AssetMetadata;
  /** Lowercased name + extension + path, filled on ingest so search does not re-lowercase every keystroke. */
  searchHaystack?: string;
}

export interface LibraryFolder {
  id: string;
  path: string;
  name: string;
  assetCount: number;
  sizeBytes: number;
  watch: boolean;
  lastScanned?: number;
  status: 'idle' | 'queued' | 'scanning' | 'interrupted' | 'completed' | 'error';
  scanProgress?: number; // 0 - 100
  totalDirs?: number;
  scannedDirs?: number;
}

export type ViewMode = 'grid' | 'list' | 'list-compact';

export type SortField = 'default' | 'name' | 'modifiedAt' | 'createdAt' | 'size' | 'category' | 'rating';
export type SortOrder = 'asc' | 'desc';

export interface FilterState {
  searchQuery: string;
  categories: AssetCategory[];
  extensions: string[];
  tags: string[];
  minRating: number;
  onlyFavorites: boolean;
  colorLabel?: string;
  folderId?: string;
  sizeRange?: { min: number; max: number };
}

export interface IndexingProgress {
  isIndexing: boolean;
  /** Mounted root this update belongs to. Progress is scoped; it is not a library-wide lock. */
  folderPath?: string;
  totalFound: number;
  processed: number;
  totalDirs?: number;
  scannedDirs?: number;
  discoveredDirs?: number;
  currentFolder?: string;
  currentFile?: string;
  phase: 'discovering' | 'scanning' | 'reconciling' | 'indexing' | 'thumbnails' | 'idle';
  queueRemaining?: number;
}
