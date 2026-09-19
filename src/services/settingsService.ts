import { ViewMode, SortField, SortOrder, AssetCategory } from '../types/asset';

export interface AppUserSettings {
  viewMode: ViewMode;
  cardSize: number;
  sortField: SortField;
  sortOrder: SortOrder;
  sidebarWidth: number;
  inspectorWidth: number;
  savedFilter: {
    categories: AssetCategory[];
    onlyFavorites: boolean;
    minRating: number;
    colorLabel?: string;
    folderId?: string;
    searchQuery?: string;
  };
}

export type AudioVisualizerViewMode = 'waveform' | 'waveform-log' | 'waveform-db' | 'spectrogram';

export interface AudioPlayerSettings {
  viewMode: AudioVisualizerViewMode;
  volume: number;
  isMuted: boolean;
  isLooping: boolean;
  playbackRate: number;
  colorTheme: 'cyan' | 'purple' | 'emerald' | 'amber';
}

export type ShadingMode = 'shaded' | 'wireframe' | 'normals' | 'clay';
export type LightingPreset = 'studio' | 'sunset' | 'cyberpunk' | 'flat';

export interface Model3DSettings {
  shadingMode: ShadingMode;
  lightingPreset: LightingPreset;
  showGrid: boolean;
  autoRotate: boolean;
}

export type AINameFormat = 'camelCase' | 'PascalCase' | 'snake_case' | 'kebab-case' | 'Title Case';

export interface LocalAISettings {
  enabled: boolean;
  model: string;
  namingCase: AINameFormat;
  executionDevice: 'gpu' | 'cpu';
  /** Pause automatic tagging of newly scanned files. Existing-library tagging is a
   * separate opt-in prompt when Local AI is enabled. Persisted so pause survives restart. */
  autoTagPaused: boolean;
}

const SETTINGS_KEY = 'assetmanager:user_preferences:v1';
const AUDIO_SETTINGS_KEY = 'assetmanager:audio_settings:v1';
const MODEL3D_SETTINGS_KEY = 'assetmanager:model3d_settings:v1';
const LOCAL_AI_SETTINGS_KEY = 'assetmanager:local_ai_settings:v1';

export const DEFAULT_USER_SETTINGS: AppUserSettings = {
  viewMode: 'grid',
  cardSize: 190,
  sortField: 'createdAt',
  sortOrder: 'desc',
  sidebarWidth: 250,
  inspectorWidth: 380,
  savedFilter: {
    categories: [],
    onlyFavorites: false,
    minRating: 0,
    searchQuery: ''
  }
};

export const DEFAULT_AUDIO_SETTINGS: AudioPlayerSettings = {
  viewMode: 'waveform',
  volume: 0.9,
  isMuted: false,
  isLooping: false,
  playbackRate: 1,
  colorTheme: 'cyan'
};

export const DEFAULT_MODEL3D_SETTINGS: Model3DSettings = {
  shadingMode: 'shaded',
  lightingPreset: 'studio',
  showGrid: true,
  autoRotate: false
};

export interface AIModelOption {
  id: string;
  name: string;
  tag: string;
  sizeFormatted: string;
  totalSizeBytes: number;
  description: string;
  specs: string;
  repo?: string;
  isCustom?: boolean;
}

// Placeholder until SettingsModal fetches the live catalog from the host.
// Qwen3-VL 2B was the only model with a clean 5/5 sweep vs SmolVLM2 500M,
// SmolVLM 256M, and LFM2-VL 450M; the others were dropped.
export const AI_MODEL_OPTIONS: AIModelOption[] = [
  {
    id: 'qwen3-vl-2b-instruct',
    name: 'Qwen3-VL 2B Instruct',
    tag: 'Recommended',
    sizeFormatted: '~1.93 GB',
    totalSizeBytes: 1926804800,
    description: 'Best benchmark result: 5/5 correct, clean 3-name output, and the fastest response after warm-up.',
    specs: '2.0B Parameters • GGUF Q4_K_M + mmproj F16 • llama.cpp vision server',
    repo: 'Qwen/Qwen3-VL-2B-Instruct-GGUF'
  }
];

export const DEFAULT_LOCAL_AI_SETTINGS: LocalAISettings = {
  enabled: false,
  model: 'qwen3-vl-2b-instruct',
  namingCase: 'camelCase',
  executionDevice: 'gpu',
  autoTagPaused: false
};


export function loadUserSettings(): AppUserSettings {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);
    if (!raw) return { ...DEFAULT_USER_SETTINGS };
    const parsed = JSON.parse(raw);
    return {
      ...DEFAULT_USER_SETTINGS,
      ...parsed,
      savedFilter: {
        ...DEFAULT_USER_SETTINGS.savedFilter,
        ...(parsed.savedFilter || {})
      }
    };
  } catch (err) {
    console.warn('Failed to load user settings from localStorage:', err);
    return { ...DEFAULT_USER_SETTINGS };
  }
}

let saveTimeout: NodeJS.Timeout | null = null;
let currentCache: AppUserSettings | null = null;

export function saveUserSettings(settings: Partial<AppUserSettings>): void {
  try {
    if (!currentCache) {
      currentCache = loadUserSettings();
    }
    currentCache = {
      ...currentCache,
      ...settings,
      savedFilter: {
        ...currentCache.savedFilter,
        ...(settings.savedFilter || {})
      }
    };

    if (saveTimeout) clearTimeout(saveTimeout);
    saveTimeout = setTimeout(() => {
      try {
        if (currentCache) {
          localStorage.setItem(SETTINGS_KEY, JSON.stringify(currentCache));
        }
      } catch (e) {
        console.warn('Failed to write user settings to localStorage:', e);
      }
    }, 80);
  } catch (err) {
    console.warn('Failed to save user settings:', err);
  }
}

// Audio Player Settings Persistence
export function loadAudioSettings(): AudioPlayerSettings {
  try {
    const raw = localStorage.getItem(AUDIO_SETTINGS_KEY);
    if (!raw) return { ...DEFAULT_AUDIO_SETTINGS };
    return {
      ...DEFAULT_AUDIO_SETTINGS,
      ...JSON.parse(raw)
    };
  } catch (err) {
    console.warn('Failed to load audio settings:', err);
    return { ...DEFAULT_AUDIO_SETTINGS };
  }
}

export function saveAudioSettings(settings: Partial<AudioPlayerSettings>): void {
  try {
    const current = loadAudioSettings();
    const updated = { ...current, ...settings };
    localStorage.setItem(AUDIO_SETTINGS_KEY, JSON.stringify(updated));
  } catch (err) {
    console.warn('Failed to save audio settings:', err);
  }
}

// 3D Viewer Settings Persistence
export function loadModel3DSettings(): Model3DSettings {
  try {
    const raw = localStorage.getItem(MODEL3D_SETTINGS_KEY);
    if (!raw) return { ...DEFAULT_MODEL3D_SETTINGS };
    return {
      ...DEFAULT_MODEL3D_SETTINGS,
      ...JSON.parse(raw)
    };
  } catch (err) {
    console.warn('Failed to load 3D settings:', err);
    return { ...DEFAULT_MODEL3D_SETTINGS };
  }
}

export function saveModel3DSettings(settings: Partial<Model3DSettings>): void {
  try {
    const current = loadModel3DSettings();
    const updated = { ...current, ...settings };
    localStorage.setItem(MODEL3D_SETTINGS_KEY, JSON.stringify(updated));
  } catch (err) {
    console.warn('Failed to save 3D settings:', err);
  }
}

// Local AI Settings Persistence
export function loadLocalAISettings(): LocalAISettings {
  try {
    const raw = localStorage.getItem(LOCAL_AI_SETTINGS_KEY);
    if (!raw) return { ...DEFAULT_LOCAL_AI_SETTINGS };
    const parsed = JSON.parse(raw);
    let model = parsed.model || DEFAULT_LOCAL_AI_SETTINGS.model;
    if (model === 'Qwen2.5-VL 3B' || model === '3b') model = 'qwen2.5-vl-3b';
    if (model === 'Qwen2.5-VL 7B' || model === '7b') model = 'qwen2.5-vl-7b';
    if (model === 'Spatial-SSRL-Qwen3VL-4B' || model === '4b' || model === 'spatial-ssrl') model = 'spatial-ssrl-qwen3vl-4b';
    return {
      ...DEFAULT_LOCAL_AI_SETTINGS,
      ...parsed,
      model
    };
  } catch (err) {
    console.warn('Failed to load local AI settings:', err);
    return { ...DEFAULT_LOCAL_AI_SETTINGS };
  }
}

export function saveLocalAISettings(settings: Partial<LocalAISettings>): void {
  try {
    const current = loadLocalAISettings();
    const updated = { ...current, ...settings };
    localStorage.setItem(LOCAL_AI_SETTINGS_KEY, JSON.stringify(updated));
  } catch (err) {
    console.warn('Failed to save local AI settings:', err);
  }
}
