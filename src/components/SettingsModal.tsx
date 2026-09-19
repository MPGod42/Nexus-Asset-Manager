import React, { useState, useEffect, useCallback, useRef } from 'react';
import { useOccludeNativeViewport } from '../utils/hwndOcclusion';
import { getAssetAPI } from '../lib/assetApi';
import { 
  Settings, 
  X, 
  Database, 
  Trash2, 
  AlertTriangle, 
  CheckCircle2, 
  Layers, 
  Folder, 
  HardDrive, 
  ShieldAlert,
  RefreshCw, 
  Info,
  Sparkles,
  Cpu,
  DownloadCloud,
  Check,
  Wrench,
  Plus,
  Tag,
  Search
} from 'lucide-react';
import {
  loadLocalAISettings,
  saveLocalAISettings,
  LocalAISettings,
  AINameFormat,
  AI_MODEL_OPTIONS,
  AIModelOption,
  DEFAULT_LOCAL_AI_SETTINGS
} from '../services/settingsService';
import { NAME_FORMAT_OPTIONS } from '../utils/nameFormatter';
import { autoTagQueue } from '../services/autoTagService';
import { DeleteModelModal } from './DeleteModelModal';
import type { HfCompatibleModel, HfModelValidation } from '../types/nativeApi';

interface SettingsModalProps {
  isOpen: boolean;
  onClose: () => void;
  totalAssetsCount: number;
  totalFoldersCount: number;
  onClearDatabase: () => Promise<void> | void;
  /** Bulk "Regenerate All Tags" — re-tags every image/3d/video asset in the library
   * (see AUTO_TAG_SUPPORTED_CATEGORIES), replacing any existing tags. Wired to
   * App.tsx's handleRegenerateTags, the same handler backing the per-asset and
   * multi-select "Regenerate Tags" context menu actions. */
  onRegenerateAllTags: () => void;
  taggableAssetsCount: number;
  /** Untagged image/3D/video assets already in the library — used to ask, when Local
   * AI is turned on, whether to generate tags for those existing files. */
  untaggedTaggableCount: number;
  onTagExistingAssets: () => void;
  onSkipExistingTags: () => void;
}

interface AIModelStatusData {
  status: 'not_downloaded' | 'downloading' | 'downloaded' | 'corrupted' | 'error';
  downloadedBytes: number;
  totalBytes: number;
  diskSize: number;
  diskSizeFormatted: string;
  modelId?: string;
  modelName: string;
  missingFiles: string[];
}

function formatModelBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 B';
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1) return `${gb >= 10 ? gb.toFixed(0) : gb.toFixed(1)} GB`;
  const mb = bytes / (1024 * 1024);
  return `${mb >= 10 ? mb.toFixed(0) : mb.toFixed(1)} MB`;
}

function formatCount(n: number): string {
  if (!n) return '0';
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(n >= 10_000 ? 0 : 1)}k`;
  return String(n);
}

function validationFromSearch(model: HfCompatibleModel): HfModelValidation {
  return {
    success: true,
    compatible: true,
    repo: model.repo,
    modelName: model.name,
    description: model.description,
    architecture: model.architecture,
    pipelineTag: model.pipelineTag,
    downloads: model.downloads,
    likes: model.likes,
    quant: model.quant,
    weights: model.weights,
    mmproj: model.mmproj,
    totalSizeBytes: model.totalSizeBytes,
    filesCount: 2,
    warnings: model.warnings
  };
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  isOpen,
  onClose,
  totalAssetsCount,
  totalFoldersCount,
  onClearDatabase,
  onRegenerateAllTags,
  taggableAssetsCount,
  untaggedTaggableCount,
  onTagExistingAssets,
  onSkipExistingTags
}) => {
  const [activeTab, setActiveTab] = useState<'database' | 'ai' | 'general' | 'about'>('database');
  const [showClearConfirm, setShowClearConfirm] = useState(false);
  const [isClearing, setIsClearing] = useState(false);
  const [clearedSuccess, setClearedSuccess] = useState(false);

  // Local AI State
  const [aiSettings, setAiSettings] = useState<LocalAISettings>(loadLocalAISettings);
  const [modelOptions, setModelOptions] = useState<AIModelOption[]>(AI_MODEL_OPTIONS);
  const [modelStatus, setModelStatus] = useState<AIModelStatusData | null>(null);
  const [downloadProgress, setDownloadProgress] = useState<{
    percent: number;
    speedMBps: number;
    downloadedBytes: number;
    totalBytes: number;
    currentFile?: string;
    fileIndex?: number;
    totalFiles?: number;
  } | null>(null);
  const [isDownloading, setIsDownloading] = useState(false);
  const [showDeleteModelModal, setShowDeleteModelModal] = useState(false);
  const [showTagExistingPrompt, setShowTagExistingPrompt] = useState(false);
  const [errorLog, setErrorLog] = useState<string[]>([]);
  const [showErrorLog, setShowErrorLog] = useState(false);

  // Custom Model Creation State
  const [showAddCustomModal, setShowAddCustomModal] = useState(false);
  const [customRepoInput, setCustomRepoInput] = useState('');
  const [customNameInput, setCustomNameInput] = useState('');
  const [customDescInput, setCustomDescInput] = useState('');
  const [isValidatingRepo, setIsValidatingRepo] = useState(false);
  const [validationResult, setValidationResult] = useState<HfModelValidation | null>(null);
  const [isAddingModel, setIsAddingModel] = useState(false);
  const [addError, setAddError] = useState<string | null>(null);
  const [hfSearchQuery, setHfSearchQuery] = useState('');
  const [hfSearchResults, setHfSearchResults] = useState<HfCompatibleModel[]>([]);
  const [isSearchingHf, setIsSearchingHf] = useState(false);
  const [hfSearchError, setHfSearchError] = useState<string | null>(null);
  const hfSearchGen = useRef(0);
  const [allowInternetPreviews, setAllowInternetPreviews] = useState(false);
  const [previewPolicyBusy, setPreviewPolicyBusy] = useState(false);
  const [explorerExtensions, setExplorerExtensions] = useState<Array<{ extension: string; enabled: boolean; explorerSupported: boolean }>>([]);
  const [explorerExtensionsBusy, setExplorerExtensionsBusy] = useState(false);

  const explorerGroups = [
    { name: '3D models', extensions: ['.glb', '.gltf', '.obj', '.fbx', '.usdz', '.ply', '.stl'], supported: true },
    { name: 'Documents & scripts', extensions: ['.txt', '.md', '.json', '.yaml', '.xml', '.csv', '.js', '.ts', '.tsx', '.py', '.c', '.cpp', '.h', '.cs', '.rs', '.go', '.html', '.css', '.sql', '.bat', '.sh', '.ps1'], supported: true },
    { name: 'Images', extensions: ['.png', '.apng', '.jpg', '.jpeg', '.webp', '.gif', '.svg', '.bmp', '.ico', '.avif', '.tiff', '.tif', '.tga', '.hdr', '.exr', '.psd', '.heic', '.heif'], supported: true },
    { name: 'PDF', extensions: ['.pdf'], supported: true },
    { name: 'Video', extensions: ['.mp4', '.webm', '.mov', '.mkv', '.avi', '.wmv', '.m4v', '.flv', '.ogv'], supported: true },
    { name: 'Audio', extensions: ['.mp3', '.wav', '.ogg', '.opus', '.flac', '.aac', '.m4a', '.aiff', '.wma'], supported: true },
    { name: 'Fonts', extensions: ['.ttf', '.otf', '.woff', '.woff2'], supported: true }
  ];

  const loadAvailableModels = useCallback(async () => {
    const api = getAssetAPI();
    if (api?.aiGetAvailableModels) {
      try {
        const models = await api.aiGetAvailableModels();
        if (Array.isArray(models) && models.length > 0) {
          const mapped: AIModelOption[] = models.map((m: any) => ({
            id: m.id,
            name: m.name,
            tag: m.tag || (m.isCustom ? 'Custom' : 'Vision AI'),
            sizeFormatted: m.totalSizeBytes ? `${(m.totalSizeBytes / (1024 * 1024)).toFixed(0)} MB` : '~800 MB',
            totalSizeBytes: m.totalSizeBytes || 800000000,
            description: m.description || `Hugging Face model: ${m.repo || m.id}`,
            specs: m.specs || (m.isCustom ? `Custom GGUF (${m.repo})` : 'GGUF Model • llama.cpp vision server'),
            repo: m.repo,
            isCustom: Boolean(m.isCustom)
          }));
          setModelOptions(mapped);
        }
      } catch (err) {
        console.warn('Failed to load available models:', err);
      }
    }
  }, []);

  // Refresh model status from main process
  const refreshModelStatus = useCallback(async (targetModelId?: string) => {
    const api = getAssetAPI();
    const modelToQuery = targetModelId || aiSettings.model;
    if (api?.aiGetModelStatus) {
      try {
        const data = await api.aiGetModelStatus(modelToQuery);
        setModelStatus(data);
        if (data.status === 'downloading') {
          setIsDownloading(true);
        } else if (data.status === 'downloaded') {
          setIsDownloading(false);
        }
      } catch (err) {
        console.warn('Failed to query AI model status:', err);
      }
    }
  }, [aiSettings.model]);

  useOccludeNativeViewport(isOpen);

  // Sync settings and model status on open
  useEffect(() => {
    if (isOpen) {
      const current = loadLocalAISettings();
      setAiSettings(current);
      loadAvailableModels();
      refreshModelStatus(current.model);
      
      // Also load error log to show any previous errors
      const api = getAssetAPI();
      if (api?.getAllowInternetPreviews) {
        api.getAllowInternetPreviews().then(setAllowInternetPreviews).catch(() => {});
      }
      if (api?.getExplorerPreviewExtensions) {
        api.getExplorerPreviewExtensions().then(setExplorerExtensions).catch(() => {});
      }
      if (api?.aiGetErrorLog) {
        api.aiGetErrorLog().then((logs: string[]) => {
          if (logs && Array.isArray(logs) && logs.length > 0) {
            setErrorLog(logs);
          }
        }).catch((err: any) => {
          console.error('Failed to load error log on open:', err);
        });
      }
    }
  }, [isOpen, refreshModelStatus, loadAvailableModels]);

  // Listen to download progress events
  useEffect(() => {
    const api = getAssetAPI();
    if (!api?.onAiDownloadProgress) return;

    const cleanup = api.onAiDownloadProgress((progress: any) => {
      setDownloadProgress({
        percent: progress.percent,
        speedMBps: progress.speedMBps,
        downloadedBytes: progress.downloadedBytes,
        totalBytes: progress.totalBytes,
        currentFile: progress.currentFile,
        fileIndex: progress.fileIndex,
        totalFiles: progress.totalFiles
      });

      if (progress.status === 'downloaded') {
        setIsDownloading(false);
        setDownloadProgress(null);
        refreshModelStatus();
        autoTagQueue.wake();
      } else if (progress.status === 'error' || progress.status === 'cancelled') {
        setIsDownloading(false);
        setDownloadProgress(null);
        refreshModelStatus();
      } else if (progress.status === 'downloading') {
        setIsDownloading(true);
      }
    });

    return () => {
      cleanup();
    };
  }, [refreshModelStatus]);

  const runHfSearch = useCallback(async (query: string) => {
    const api = getAssetAPI();
    if (!api?.aiSearchHfModels) return;
    const gen = ++hfSearchGen.current;
    setIsSearchingHf(true);
    setHfSearchError(null);
    try {
      const res = await api.aiSearchHfModels(query);
      if (gen !== hfSearchGen.current) return;
      if (res?.success) {
        const models = Array.isArray(res.models) ? res.models : [];
        setHfSearchResults(models);
        if (models.length === 0) {
          setHfSearchError(
            query.trim()
              ? 'No compatible vision GGUF models matched that search.'
              : 'No compatible models found right now.'
          );
        }
      } else {
        setHfSearchResults([]);
        setHfSearchError(res?.error || 'Search failed');
      }
    } catch (err: any) {
      if (gen !== hfSearchGen.current) return;
      setHfSearchResults([]);
      setHfSearchError(err?.message || 'Search failed');
    } finally {
      if (gen === hfSearchGen.current) setIsSearchingHf(false);
    }
  }, []);

  useEffect(() => {
    if (!showAddCustomModal) return;
    const handle = window.setTimeout(() => {
      void runHfSearch(hfSearchQuery);
    }, hfSearchQuery.trim() ? 400 : 0);
    return () => window.clearTimeout(handle);
  }, [showAddCustomModal, hfSearchQuery, runHfSearch]);

  const applyCompatibleModel = (model: HfCompatibleModel) => {
    setCustomRepoInput(model.repo);
    setCustomNameInput(model.name);
    if (!customDescInput.trim()) {
      setCustomDescInput(model.description || '');
    }
    setValidationResult(validationFromSearch(model));
    setAddError(null);
  };

  const handleValidateRepo = async () => {
    const clean = customRepoInput.trim();
    if (!clean) return;
    setIsValidatingRepo(true);
    setValidationResult(null);
    setAddError(null);
    const api = getAssetAPI();
    if (api?.aiValidateModelRepo) {
      try {
        const res = await api.aiValidateModelRepo(clean);
        setValidationResult(res);
        if (res.success) {
          if (!customNameInput.trim() && res.modelName) {
            setCustomNameInput(res.modelName);
          }
          if (res.repo) setCustomRepoInput(res.repo);
        }
      } catch (err: any) {
        setValidationResult({
          success: false,
          compatible: false,
          repo: clean,
          totalSizeBytes: 0,
          filesCount: 0,
          error: err?.message || 'Failed to validate repository'
        });
      } finally {
        setIsValidatingRepo(false);
      }
    }
  };

  const handleAddCustomModel = async () => {
    const cleanRepo = customRepoInput.trim();
    if (!cleanRepo) return;
    setIsAddingModel(true);
    setAddError(null);
    const api = getAssetAPI();
    if (api?.aiAddCustomModel) {
      try {
        const res = await api.aiAddCustomModel({
          name: customNameInput.trim() || cleanRepo,
          repo: cleanRepo,
          description: customDescInput.trim() || undefined
        });
        if (res.success && res.model) {
          setShowAddCustomModal(false);
          setCustomRepoInput('');
          setCustomNameInput('');
          setCustomDescInput('');
          setValidationResult(null);
          await loadAvailableModels();
          await handleSelectModel(res.model.id);
        } else {
          setAddError(res.error || 'Failed to add model');
        }
      } catch (err: any) {
        setAddError(err?.message || 'Failed to add custom model');
      } finally {
        setIsAddingModel(false);
      }
    }
  };

  const handleRemoveCustomModel = async (e: React.MouseEvent, modelId: string) => {
    e.stopPropagation();
    if (!confirm('Are you sure you want to remove this custom model and delete its files?')) return;
    const api = getAssetAPI();
    if (api?.aiRemoveCustomModel) {
      try {
        await api.aiRemoveCustomModel(modelId);
        await loadAvailableModels();
        if (aiSettings.model === modelId) {
          await handleSelectModel(DEFAULT_LOCAL_AI_SETTINGS.model);
        } else {
          await refreshModelStatus();
        }
      } catch (err) {
        console.error('Failed to remove custom model:', err);
      }
    }
  };

  if (!isOpen) return null;

  const handleConfirmClear = async () => {
    try {
      setIsClearing(true);
      await onClearDatabase();
      setIsClearing(false);
      setShowClearConfirm(false);
      setClearedSuccess(true);
      setTimeout(() => {
        setClearedSuccess(false);
      }, 3500);
    } catch (err) {
      console.error('Error clearing database:', err);
      setIsClearing(false);
    }
  };

  // Toggle Enable Local AI
  const handleToggleLocalAI = async () => {
    if (aiSettings.enabled) {
      // User is disabling Local AI
      if (modelStatus && (modelStatus.status === 'downloaded' || modelStatus.diskSize > 0)) {
        // Prompt user whether they want to delete model files and show size
        setShowDeleteModelModal(true);
      } else {
        const updated = { ...aiSettings, enabled: false };
        setAiSettings(updated);
        saveLocalAISettings(updated);
        autoTagQueue.clearAutomaticQueue();
      }
    } else {
      // User is enabling Local AI
      const updated = { ...aiSettings, enabled: true };
      setAiSettings(updated);
      saveLocalAISettings(updated);

      // If model not yet downloaded, trigger download
      if (!modelStatus || modelStatus.status === 'not_downloaded' || modelStatus.status === 'corrupted') {
        handleStartDownload();
      }

      if (untaggedTaggableCount > 0) {
        autoTagQueue.setSuspended(true);
        setShowTagExistingPrompt(true);
      }
    }
  };

  // Select active model
  const handleSelectModel = async (modelId: string) => {
    if (isDownloading) return;
    const updated = { ...aiSettings, model: modelId };
    setAiSettings(updated);
    saveLocalAISettings(updated);
    const api = getAssetAPI();
    if (api?.aiSetModel) {
      await api.aiSetModel(modelId);
    }
    await refreshModelStatus(modelId);
  };

  const loadErrorLog = async () => {
    const api = getAssetAPI();
    if (api?.aiGetErrorLog) {
      try {
        const logs = await api.aiGetErrorLog();
        if (logs && Array.isArray(logs)) {
          setErrorLog(logs);
          setShowErrorLog(true);
        } else {
          console.warn('Error log returned invalid data:', logs);
          setErrorLog([]);
          setShowErrorLog(true);
        }
      } catch (err) {
        console.error('Failed to load error log:', err);
        setErrorLog(['Error: Failed to load error log - ' + String(err)]);
        setShowErrorLog(true);
      }
    }
  };

  const handleCopyErrorLog = async () => {
    const logText = errorLog.join('\n');
    try {
      await navigator.clipboard.writeText(logText);
      alert('Error log copied to clipboard!');
    } catch (err) {
      console.error('Failed to copy error log:', err);
    }
  };

  const handleClearErrorLog = async () => {
    const api = getAssetAPI();
    if (api?.aiClearErrorLog) {
      try {
        await api.aiClearErrorLog();
        setErrorLog([]);
        setShowErrorLog(false);
      } catch (err) {
        console.error('Failed to clear error log:', err);
      }
    }
  };

  const handleOpenModelsDirectory = async () => {
    const api = getAssetAPI();
    if (api?.aiOpenModelsDirectory) {
      try {
        await api.aiOpenModelsDirectory();
      } catch (err) {
        console.error('Failed to open models directory:', err);
      }
    }
  };

  const handleStartDownload = async (targetModelId?: string) => {
    const api = getAssetAPI();
    const modelToDownload = targetModelId || aiSettings.model;

    if (api?.aiStartDownload) {
      setIsDownloading(true);
      setDownloadProgress({
        percent: 0,
        speedMBps: 0,
        downloadedBytes: 0,
        totalBytes: 0,
        currentFile: 'Starting download...'
      });

      try {
        const res = await api.aiStartDownload(modelToDownload);
        if (!res?.success) {
          setIsDownloading(false);
          setDownloadProgress(null);
          console.error('Failed to start AI model download:', res?.error);
          await refreshModelStatus(modelToDownload);
        }
      } catch (err) {
        setIsDownloading(false);
        setDownloadProgress(null);
        console.error('Failed to start AI model download:', err);
      }
    }
  };

  const handleCancelDownload = async () => {
    const api = getAssetAPI();
    if (api?.aiCancelDownload) {
      await api.aiCancelDownload();
      setIsDownloading(false);
      setDownloadProgress(null);
      await refreshModelStatus(aiSettings.model);
    }
  };

  const handleConfirmDeleteModel = async () => {
    const api = getAssetAPI();
    if (api?.aiDeleteModel) {
      await api.aiDeleteModel(aiSettings.model);
      await refreshModelStatus(aiSettings.model);
    }
    const updated = { ...aiSettings, enabled: false };
    setAiSettings(updated);
    saveLocalAISettings(updated);
    autoTagQueue.clearAutomaticQueue();
    setShowDeleteModelModal(false);
  };

  const handleKeepModelOnDisk = () => {
    const updated = { ...aiSettings, enabled: false };
    setAiSettings(updated);
    saveLocalAISettings(updated);
    autoTagQueue.clearAutomaticQueue();
    setShowDeleteModelModal(false);
  };

  const handleConfirmTagExisting = () => {
    setShowTagExistingPrompt(false);
    autoTagQueue.setSuspended(false);
    onTagExistingAssets();
  };

  const handleSkipTagExisting = () => {
    setShowTagExistingPrompt(false);
    autoTagQueue.setSuspended(false);
    requestAnimationFrame(() => onSkipExistingTags());
  };

  const handleUpdateNamingFormat = (format: AINameFormat) => {
    const updated = { ...aiSettings, namingCase: format };
    setAiSettings(updated);
    saveLocalAISettings(updated);
  };

  const handleUpdateDevice = (device: 'gpu' | 'cpu') => {
    const updated = { ...aiSettings, executionDevice: device };
    setAiSettings(updated);
    saveLocalAISettings(updated);
  };

  const handleToggleAutoTag = () => {
    const updated = { ...aiSettings, autoTagPaused: !aiSettings.autoTagPaused };
    setAiSettings(updated);
    saveLocalAISettings(updated);
    // Wake the queue immediately on resume rather than waiting for the next scan.
    if (!updated.autoTagPaused) {
      autoTagQueue.wake();
    }
  };

  const isModelReady = modelStatus?.status === 'downloaded';

  const handleRequestClose = () => {
    if (showTagExistingPrompt) {
      handleSkipTagExisting();
    }
    onClose();
  };

  return (
    <div className="modal-overlay" onClick={handleRequestClose}>
      <div 
        className="modal-container settings-modal-container"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Modal Header */}
        <div className="modal-header">
          <div className="modal-title-group">
            <div className="modal-icon-badge">
              <Settings size={18} className="text-blue-400" />
            </div>
            <div>
              <h2 className="modal-title">Settings</h2>
              <p className="modal-subtitle">Manage application configuration, Local AI models, and database storage</p>
            </div>
          </div>
          <button 
            className="modal-close-btn"
            onClick={handleRequestClose}
            title="Close Settings (Esc)"
          >
            <X size={16} />
          </button>
        </div>

        {/* Modal Body with Sidebar Tabs */}
        <div className="settings-modal-body">
          {/* Settings Tabs Sidebar */}
          <div className="settings-nav-sidebar">
            <button
              className={`settings-nav-item ${activeTab === 'database' ? 'active' : ''}`}
              onClick={() => setActiveTab('database')}
            >
              <Database size={15} />
              <span>Database & Storage</span>
            </button>

            <button
              className={`settings-nav-item ${activeTab === 'ai' ? 'active' : ''}`}
              onClick={() => setActiveTab('ai')}
            >
              <Sparkles size={15} className={aiSettings.enabled ? 'text-purple-400' : ''} />
              <span>Local AI</span>
              <span
                style={{
                  marginLeft: 'auto',
                  fontSize: '10px',
                  fontWeight: 700,
                  padding: '1px 6px',
                  borderRadius: '8px',
                  backgroundColor: aiSettings.enabled
                    ? isModelReady
                      ? 'rgba(16, 185, 129, 0.2)'
                      : 'rgba(59, 130, 246, 0.2)'
                    : 'rgba(100, 116, 139, 0.2)',
                  color: aiSettings.enabled
                    ? isModelReady
                      ? '#34d399'
                      : '#60a5fa'
                    : '#94a3b8'
                }}
              >
                {aiSettings.enabled ? (isModelReady ? 'READY' : 'ON') : 'OFF'}
              </span>
            </button>

            <button
              className={`settings-nav-item ${activeTab === 'general' ? 'active' : ''}`}
              onClick={() => setActiveTab('general')}
            >
              <HardDrive size={15} />
              <span>General</span>
            </button>
            <button
              className={`settings-nav-item ${activeTab === 'about' ? 'active' : ''}`}
              onClick={() => setActiveTab('about')}
            >
              <Info size={15} />
              <span>About</span>
            </button>
          </div>

          {/* Settings Tab Content */}
          <div className="settings-tab-content">
            {/* Database Tab */}
            {activeTab === 'database' && (
              <div className="settings-section">
                <div className="settings-section-header">
                  <h3 className="settings-section-title">Database & Index Storage</h3>
                  <p className="settings-section-desc">
                    SQLite local index engine, mounted folder registry, and asset metadata cache.
                  </p>
                </div>

                {clearedSuccess && (
                  <div className="settings-alert-success">
                    <CheckCircle2 size={16} className="text-emerald-400 flex-shrink-0" />
                    <span>Database index has been successfully cleared and reset.</span>
                  </div>
                )}

                {/* Database Statistics Cards */}
                <div className="settings-stats-grid">
                  <div className="settings-stat-card">
                    <div className="settings-stat-icon text-blue-400">
                      <Layers size={18} />
                    </div>
                    <div className="settings-stat-info">
                      <span className="settings-stat-label">Indexed Assets</span>
                      <span className="settings-stat-value">{totalAssetsCount.toLocaleString()}</span>
                    </div>
                  </div>

                  <div className="settings-stat-card">
                    <div className="settings-stat-icon text-amber-400">
                      <Folder size={18} />
                    </div>
                    <div className="settings-stat-info">
                      <span className="settings-stat-label">Mounted Folders</span>
                      <span className="settings-stat-value">{totalFoldersCount}</span>
                    </div>
                  </div>

                  <div className="settings-stat-card">
                    <div className="settings-stat-icon text-emerald-400">
                      <Database size={18} />
                    </div>
                    <div className="settings-stat-info">
                      <span className="settings-stat-label">Engine</span>
                      <span className="settings-stat-value text-sm font-semibold">SQLite 3 (WAL)</span>
                    </div>
                  </div>
                </div>

                {/* Maintenance Actions / Clear Database */}
                <div className="settings-card-group">
                  <div className="settings-action-card danger-card">
                    <div className="settings-action-card-header">
                      <div className="flex items-center gap-2.5">
                        <div className="danger-icon-badge">
                          <Trash2 size={16} className="text-rose-400" />
                        </div>
                        <div>
                          <h4 className="settings-card-heading text-rose-300">Clear Database</h4>
                          <p className="settings-card-subtext">
                            Purges all indexed asset records and unmounts all folders from the database.
                          </p>
                        </div>
                      </div>
                      <button
                        className="btn-danger-outline"
                        onClick={() => setShowClearConfirm(true)}
                        disabled={isClearing}
                      >
                        <Trash2 size={13} />
                        <span>Clear Database</span>
                      </button>
                    </div>

                    <div className="settings-safe-notice">
                      <ShieldAlert size={14} className="text-slate-400 flex-shrink-0" />
                      <span>
                        <strong>Safe Action:</strong> This operation only resets the local index and cache. Your original 3D models, textures, audio, and files on disk will <strong>never</strong> be deleted or altered.
                      </span>
                    </div>
                  </div>
                </div>
              </div>
            )}

            {/* Local AI Tab */}
            {activeTab === 'ai' && (
              <div className="settings-section">
                <div className="settings-section-header">
                  <h3 className="settings-section-title">Local AI & 3D Computer Vision</h3>
                  <p className="settings-section-desc">
                    Private, on-device GGUF vision models (llama.cpp) for automatic 3D recognition, tags, and file name suggestions.
                  </p>
                </div>

                <div className="settings-card-group">
                  {/* Enable Local AI Primary Toggle */}
                  <div 
                    className="settings-preference-row"
                    style={{
                      backgroundColor: aiSettings.enabled ? 'rgba(139, 92, 246, 0.08)' : undefined,
                      borderColor: aiSettings.enabled ? 'rgba(139, 92, 246, 0.3)' : undefined
                    }}
                  >
                    <div>
                      <div className="flex items-center gap-2">
                        <h4 className="settings-preference-title">Enable Local AI</h4>
                        {aiSettings.enabled && (
                          <span className="badge-active" style={{ backgroundColor: 'rgba(139, 92, 246, 0.2)', color: '#c084fc' }}>
                            Active
                          </span>
                        )}
                      </div>
                      <p className="settings-preference-desc">
                        Enables 3D visual analysis, adds "Suggest file name" to right-click context menus, and runs offline on your GPU/CPU via llama.cpp.
                      </p>
                    </div>

                    {/* Toggle Switch */}
                    <button
                      type="button"
                      role="switch"
                      aria-checked={aiSettings.enabled}
                      onClick={handleToggleLocalAI}
                      style={{
                        width: '44px',
                        height: '24px',
                        borderRadius: '12px',
                        backgroundColor: aiSettings.enabled ? '#8b5cf6' : '#334155',
                        position: 'relative',
                        transition: 'background-color 0.2s ease',
                        cursor: 'pointer',
                        padding: 0,
                        border: 'none',
                        flexShrink: 0,
                        outline: 'none',
                        display: 'block'
                      }}
                      title={aiSettings.enabled ? 'Click to disable Local AI' : 'Click to enable Local AI'}
                    >
                      <span
                        style={{
                          display: 'block',
                          width: '18px',
                          height: '18px',
                          borderRadius: '50%',
                          backgroundColor: '#ffffff',
                          position: 'absolute',
                          top: '3px',
                          left: aiSettings.enabled ? '23px' : '3px',
                          transition: 'left 0.2s cubic-bezier(0.4, 0, 0.2, 1)',
                          boxShadow: '0 1px 3px rgba(0, 0, 0, 0.4)'
                        }}
                      />
                    </button>
                  </div>

                  {/* Automatic Background Tagging */}
                  <div
                    style={{
                      padding: '16px',
                      backgroundColor: 'rgba(15, 23, 42, 0.7)',
                      border: '1px solid #1e293b',
                      borderRadius: '8px',
                      display: 'flex',
                      alignItems: 'flex-start',
                      justifyContent: 'space-between',
                      gap: '12px'
                    }}
                  >
                    <div>
                      <h4 style={{ display: 'flex', alignItems: 'center', gap: '6px', fontWeight: 600, color: '#f1f5f9', fontSize: '13px', marginBottom: '4px' }}>
                        <Tag size={14} className="text-purple-400" />
                        Automatic Tagging
                      </h4>
                      <p style={{ fontSize: '12px', color: '#94a3b8', marginBottom: '6px' }}>
                        Runs in the background as new files are scanned, adding a few descriptive tags from each asset's thumbnail. Never renames or modifies a file, and never overwrites tags you've already set. Existing files are only tagged if you opt in when enabling Local AI. Pausing here persists across restarts.
                      </p>
                      <p style={{
                        fontSize: '11px',
                        fontWeight: 600,
                        color: !aiSettings.enabled ? '#f59e0b' : aiSettings.autoTagPaused ? '#94a3b8' : modelStatus?.status !== 'downloaded' ? '#f59e0b' : '#34d399'
                      }}>
                        {!aiSettings.enabled
                          ? '○ Off — enable Local AI above to start tagging assets automatically.'
                          : aiSettings.autoTagPaused
                          ? '‖ Paused — resume with the switch to the right.'
                          : modelStatus?.status !== 'downloaded'
                          ? '○ Waiting on the model download below before it can tag anything.'
                          : '● Active — tagging newly scanned untagged assets in the background.'}
                      </p>
                      <button
                        className="modal-btn-secondary"
                        onClick={onRegenerateAllTags}
                        disabled={!aiSettings.enabled || modelStatus?.status !== 'downloaded' || taggableAssetsCount === 0}
                        style={{ fontSize: '12px', padding: '5px 12px' }}
                        title={
                          taggableAssetsCount === 0
                            ? 'No image/3D/video assets in the library to tag'
                            : `Re-tag all ${taggableAssetsCount.toLocaleString()} eligible assets, replacing any existing tags`
                        }
                      >
                        <RefreshCw size={13} style={{ marginRight: '5px' }} />
                        <span>Regenerate All Tags{taggableAssetsCount > 0 ? ` (${taggableAssetsCount.toLocaleString()})` : ''}</span>
                      </button>
                    </div>

                    <button
                      type="button"
                      role="switch"
                      aria-checked={!aiSettings.autoTagPaused}
                      onClick={handleToggleAutoTag}
                      style={{
                        width: '44px',
                        height: '24px',
                        borderRadius: '12px',
                        backgroundColor: !aiSettings.autoTagPaused ? '#8b5cf6' : '#334155',
                        position: 'relative',
                        transition: 'background-color 0.2s ease',
                        cursor: 'pointer',
                        padding: 0,
                        border: 'none',
                        flexShrink: 0,
                        outline: 'none',
                        display: 'block'
                      }}
                      title={aiSettings.autoTagPaused ? 'Automatic tagging is paused — click to resume' : 'Click to pause automatic tagging'}
                    >
                      <span
                        style={{
                          display: 'block',
                          width: '18px',
                          height: '18px',
                          borderRadius: '50%',
                          backgroundColor: '#ffffff',
                          position: 'absolute',
                          top: '3px',
                          left: !aiSettings.autoTagPaused ? '23px' : '3px',
                          transition: 'left 0.2s cubic-bezier(0.4, 0, 0.2, 1)',
                          boxShadow: '0 1px 3px rgba(0, 0, 0, 0.4)'
                        }}
                      />
                    </button>
                  </div>

                  {/* Vision-Language Model Selection */}
                  <div
                    style={{
                      padding: '16px',
                      backgroundColor: 'rgba(15, 23, 42, 0.7)',
                      border: '1px solid #1e293b',
                      borderRadius: '8px',
                      display: 'flex',
                      flexDirection: 'column',
                      gap: '12px'
                    }}
                  >
                    <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
                      <div>
                        <h4 style={{ fontWeight: 600, color: '#f1f5f9', fontSize: '13px' }}>
                          Vision models (llama.cpp GGUF)
                        </h4>
                        <p style={{ fontSize: '12px', color: '#94a3b8', marginTop: '2px' }}>
                          Select the built-in model or add a Hugging Face vision GGUF that includes an mmproj projector.
                        </p>
                      </div>

                      <button
                        type="button"
                        onClick={() => {
                          setCustomRepoInput('');
                          setCustomNameInput('');
                          setCustomDescInput('');
                          setValidationResult(null);
                          setAddError(null);
                          setHfSearchQuery('');
                          setHfSearchResults([]);
                          setHfSearchError(null);
                          setShowAddCustomModal(true);
                        }}
                        style={{
                          display: 'inline-flex',
                          alignItems: 'center',
                          gap: '6px',
                          padding: '6px 12px',
                          borderRadius: '6px',
                          backgroundColor: 'rgba(139, 92, 246, 0.15)',
                          border: '1px solid rgba(139, 92, 246, 0.4)',
                          color: '#c084fc',
                          fontSize: '12px',
                          fontWeight: 600,
                          cursor: 'pointer',
                          transition: 'all 0.15s ease'
                        }}
                        onMouseEnter={(e) => {
                          e.currentTarget.style.backgroundColor = 'rgba(139, 92, 246, 0.25)';
                          e.currentTarget.style.borderColor = 'rgba(139, 92, 246, 0.6)';
                        }}
                        onMouseLeave={(e) => {
                          e.currentTarget.style.backgroundColor = 'rgba(139, 92, 246, 0.15)';
                          e.currentTarget.style.borderColor = 'rgba(139, 92, 246, 0.4)';
                        }}
                      >
                        <Plus size={14} />
                        <span>Add Custom Model</span>
                      </button>
                    </div>

                    <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(260px, 1fr))', gap: '12px', marginTop: '4px' }}>
                      {modelOptions.map((option) => {
                        const isSelected = aiSettings.model === option.id;
                        // Green = the benchmarked, recommended default. Amber = a real
                        // but known trade-off (accurate-but-slow, or fast-but-unreliable).
                        // Purple = everything else (custom models, untested larger models).
                        const isRecommended = option.tag === 'Recommended';
                        const isTradeoff = option.tag === 'Accurate, but slow & unstructured'
                          || option.tag === 'Fast, but unreliable'
                          || option.tag === 'Not recommended';
                        const badgeBg = option.isCustom
                          ? 'rgba(236, 72, 153, 0.15)'
                          : isRecommended
                          ? 'rgba(16, 185, 129, 0.15)'
                          : isTradeoff
                          ? 'rgba(245, 158, 11, 0.15)'
                          : 'rgba(168, 85, 247, 0.15)';
                        const badgeColor = option.isCustom
                          ? '#f472b6'
                          : isRecommended
                          ? '#6ee7b7'
                          : isTradeoff
                          ? '#fcd34d'
                          : '#d8b4fe';
                        const badgeBorder = option.isCustom
                          ? '1px solid rgba(236, 72, 153, 0.3)'
                          : isRecommended
                          ? '1px solid rgba(16, 185, 129, 0.3)'
                          : isTradeoff
                          ? '1px solid rgba(245, 158, 11, 0.3)'
                          : '1px solid rgba(168, 85, 247, 0.3)';

                        return (
                          <div
                            key={option.id}
                            onClick={() => handleSelectModel(option.id)}
                            style={{
                              padding: '14px',
                              borderRadius: '8px',
                              textAlign: 'left',
                              backgroundColor: isSelected ? 'rgba(139, 92, 246, 0.12)' : 'rgba(30, 41, 59, 0.45)',
                              border: isSelected ? '1px solid #8b5cf6' : '1px solid rgba(255, 255, 255, 0.08)',
                              display: 'flex',
                              flexDirection: 'column',
                              gap: '8px',
                              cursor: isDownloading ? 'not-allowed' : 'pointer',
                              position: 'relative',
                              transition: 'all 0.2s ease'
                            }}
                          >
                            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', width: '100%' }}>
                              <div style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
                                <span style={{ fontWeight: 600, fontSize: '13px', color: isSelected ? '#c084fc' : '#f1f5f9' }}>
                                  {option.name}
                                </span>
                                <span
                                  style={{
                                    fontSize: '10px',
                                    fontWeight: 700,
                                    padding: '1px 6px',
                                    borderRadius: '10px',
                                    backgroundColor: badgeBg,
                                    color: badgeColor,
                                    border: badgeBorder
                                  }}
                                >
                                  {option.tag}
                                </span>
                              </div>
                              <div style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
                                <span style={{ fontSize: '11px', color: '#94a3b8', fontFamily: 'var(--font-mono)' }}>
                                  ~{option.sizeFormatted}
                                </span>
                                {isSelected && <Check size={14} className="text-purple-400" />}
                                {option.isCustom && (
                                  <button
                                    type="button"
                                    onClick={(e) => handleRemoveCustomModel(e, option.id)}
                                    title="Remove this custom model"
                                    style={{
                                      background: 'none',
                                      border: 'none',
                                      color: '#94a3b8',
                                      cursor: 'pointer',
                                      padding: '2px',
                                      borderRadius: '4px',
                                      display: 'flex',
                                      alignItems: 'center'
                                    }}
                                    onMouseEnter={(e) => (e.currentTarget.style.color = '#f87171')}
                                    onMouseLeave={(e) => (e.currentTarget.style.color = '#94a3b8')}
                                  >
                                    <Trash2 size={13} />
                                  </button>
                                )}
                              </div>
                            </div>

                            <p style={{ fontSize: '11.5px', color: '#94a3b8', lineHeight: '1.45' }}>
                              {option.description}
                            </p>

                            <div
                              style={{
                                fontSize: '10.5px',
                                fontFamily: 'var(--font-mono)',
                                color: isSelected ? '#c084fc' : '#64748b',
                                marginTop: '2px'
                              }}
                            >
                              {option.specs}
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  </div>

                  {/* Active Model Management & Download Card */}
                  {(() => {
                    const activeOption = modelOptions.find((o) => o.id === aiSettings.model) || modelOptions[0] || AI_MODEL_OPTIONS[0];
                    return (
                      <div
                        style={{
                          padding: '16px',
                          backgroundColor: 'rgba(15, 23, 42, 0.7)',
                          border: '1px solid #1e293b',
                          borderRadius: '8px',
                          display: 'flex',
                          flexDirection: 'column',
                          gap: '12px'
                        }}
                      >
                        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
                          <div className="flex items-center gap-3">
                            <div
                              style={{
                                width: '36px',
                                height: '36px',
                                borderRadius: '8px',
                                backgroundColor: 'rgba(139, 92, 246, 0.15)',
                                border: '1px solid rgba(139, 92, 246, 0.3)',
                                display: 'flex',
                                alignItems: 'center',
                                justifyContent: 'center'
                              }}
                            >
                              <Sparkles size={18} className="text-purple-400" />
                            </div>
                            <div>
                              <div className="flex items-center gap-2">
                                <h4 style={{ fontWeight: 600, color: '#f1f5f9', fontSize: '13px' }}>
                                  {activeOption.name}
                                </h4>
                                <span style={{ fontSize: '11px', color: '#94a3b8' }}>
                                  (~{activeOption.sizeFormatted})
                                </span>
                              </div>
                              <p style={{ fontSize: '12px', color: '#94a3b8', marginTop: '2px' }}>
                                Active vision-language model for 3D topology & semantic naming
                              </p>
                            </div>
                          </div>

                          {/* Status Badge */}
                          <div>
                            {modelStatus?.status === 'downloaded' ? (
                              <div className="flex items-center gap-1.5" style={{ color: '#34d399', fontSize: '12px', fontWeight: 600 }}>
                                <CheckCircle2 size={15} />
                                <span>Downloaded & Verified ({modelStatus.diskSizeFormatted})</span>
                              </div>
                            ) : isDownloading ? (
                              <div className="flex items-center gap-1.5" style={{ color: '#60a5fa', fontSize: '12px', fontWeight: 600 }}>
                                <RefreshCw size={14} className="spin-anim" />
                                <span>Downloading ({downloadProgress?.percent || 0}%)</span>
                              </div>
                            ) : modelStatus?.status === 'corrupted' ? (
                              <div className="flex items-center gap-1.5" style={{ color: '#fbbf24', fontSize: '12px', fontWeight: 600 }}>
                                <AlertTriangle size={15} />
                                <span>Files Incomplete / Needs Repair</span>
                              </div>
                            ) : (
                              <div className="flex items-center gap-1.5" style={{ color: '#94a3b8', fontSize: '12px' }}>
                                <span>Not Downloaded</span>
                              </div>
                            )}
                          </div>
                        </div>

                        {/* Download Progress Bar */}
                        {isDownloading && (
                          <div style={{ marginTop: '4px' }}>
                            <div
                              style={{
                                height: '6px',
                                backgroundColor: 'rgba(30, 41, 59, 0.8)',
                                borderRadius: '3px',
                                overflow: 'hidden',
                                position: 'relative'
                              }}
                            >
                              <div
                                style={{
                                  height: '100%',
                                  width: `${downloadProgress?.percent || 0}%`,
                                  background: 'linear-gradient(90deg, #8b5cf6, #3b82f6)',
                                  transition: 'width 0.2s ease'
                                }}
                              />
                            </div>
                            <div
                              style={{
                                display: 'flex',
                                justifyContent: 'space-between',
                                fontSize: '11px',
                                color: '#94a3b8',
                                marginTop: '6px'
                              }}
                            >
                              <span className="truncate" style={{ maxWidth: '70%' }}>
                                {downloadProgress?.fileIndex && downloadProgress?.totalFiles ? `[${downloadProgress.fileIndex}/${downloadProgress.totalFiles}] ` : ''}
                                {downloadProgress?.currentFile || 'Downloading model weights...'}
                              </span>
                              <span>
                                {downloadProgress?.speedMBps ? `${downloadProgress.speedMBps} MB/s • ` : ''}
                                {downloadProgress?.percent || 0}%
                              </span>
                            </div>
                          </div>
                        )}

                        {/* Missing Files Info */}
                        {modelStatus?.missingFiles && modelStatus.missingFiles.length > 0 && !isDownloading && (
                          <div
                            style={{
                              backgroundColor: 'rgba(251, 146, 60, 0.1)',
                              border: '1px solid rgba(251, 146, 60, 0.3)',
                              borderRadius: '6px',
                              padding: '8px',
                              marginTop: '8px',
                              fontSize: '11px',
                              color: '#fb923c'
                            }}
                          >
                            <div style={{ fontWeight: 600, marginBottom: '4px' }}>Missing/Incomplete Files:</div>
                            {modelStatus.missingFiles.slice(0, 3).map((file, idx) => (
                              <div key={idx} style={{ fontSize: '10px', color: '#fdba74' }}>
                                • {file}
                              </div>
                            ))}
                            {modelStatus.missingFiles.length > 3 && (
                              <div style={{ fontSize: '10px', color: '#fdba74' }}>
                                + {modelStatus.missingFiles.length - 3} more
                              </div>
                            )}
                          </div>
                        )}

                        {/* Model Actions */}
                        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '8px', paddingTop: '4px' }}>
                          <div style={{ display: 'flex', gap: '6px' }}>
                            <button
                              className="modal-btn-secondary"
                              onClick={loadErrorLog}
                              style={{ fontSize: '12px', padding: '5px 12px' }}
                              title="View download error log"
                            >
                              <AlertTriangle size={13} style={{ marginRight: '5px' }} />
                              <span>Error Log</span>
                            </button>
                            <button
                              className="modal-btn-secondary"
                              onClick={handleOpenModelsDirectory}
                              style={{ fontSize: '12px', padding: '5px 12px' }}
                              title="Open the models directory in file explorer"
                            >
                              <Folder size={13} style={{ marginRight: '5px' }} />
                              <span>Open Directory</span>
                            </button>
                          </div>

                          <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
                            {isDownloading ? (
                              <button
                                className="modal-btn-secondary"
                                onClick={handleCancelDownload}
                                style={{ fontSize: '12px', padding: '5px 12px' }}
                              >
                                Cancel Download
                              </button>
                            ) : modelStatus?.status === 'downloaded' ? (
                              <>
                                <button
                                  className="modal-btn-secondary"
                                  onClick={() => handleStartDownload(activeOption.id)}
                                  style={{ fontSize: '12px', padding: '5px 12px' }}
                                  title="Verify and repair any missing files"
                                >
                                  <Wrench size={13} style={{ marginRight: '5px' }} />
                                  <span>Verify / Repair</span>
                                </button>
                                <button
                                  className="btn-danger-outline"
                                  onClick={() => setShowDeleteModelModal(true)}
                                  style={{ fontSize: '12px', padding: '5px 12px' }}
                                >
                                  <Trash2 size={13} />
                                  <span>Delete Model</span>
                                </button>
                              </>
                            ) : modelStatus?.status === 'corrupted' ? (
                              <button
                                className="modal-btn-primary"
                                onClick={() => handleStartDownload(activeOption.id)}
                                style={{
                                  fontSize: '12px',
                                  padding: '5px 14px',
                                  background: 'linear-gradient(135deg, #f59e0b, #d97706)'
                                }}
                              >
                                <Wrench size={13} style={{ marginRight: '5px' }} />
                                <span>Repair Model Files</span>
                              </button>
                            ) : (
                              <button
                                className="modal-btn-primary"
                                onClick={() => handleStartDownload(activeOption.id)}
                                style={{
                                  fontSize: '12px',
                                  padding: '5px 14px',
                                  background: 'linear-gradient(135deg, #8b5cf6, #6d28d9)'
                                }}
                              >
                                <DownloadCloud size={14} style={{ marginRight: '5px' }} />
                                <span>Download {activeOption.name} ({activeOption.sizeFormatted})</span>
                              </button>
                            )}
                          </div>
                        </div>
                      </div>
                    );
                  })()}

                  {/* Suggestion Format Settings */}
                  <div
                    style={{
                      padding: '16px',
                      backgroundColor: 'rgba(15, 23, 42, 0.7)',
                      border: '1px solid #1e293b',
                      borderRadius: '8px'
                    }}
                  >
                    <h4 style={{ fontWeight: 600, color: '#f1f5f9', fontSize: '13px', marginBottom: '4px' }}>
                      File Name Suggestion Format
                    </h4>
                    <p style={{ fontSize: '12px', color: '#94a3b8', marginBottom: '12px' }}>
                      Choose the default casing style applied to generated file names. The original file extension is always preserved.
                    </p>

                    <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(130px, 1fr))', gap: '8px' }}>
                      {NAME_FORMAT_OPTIONS.map((opt) => {
                        const isSelected = aiSettings.namingCase === opt.id;
                        return (
                          <button
                            key={opt.id}
                            onClick={() => handleUpdateNamingFormat(opt.id)}
                            style={{
                              padding: '10px',
                              borderRadius: '6px',
                              textAlign: 'left',
                              backgroundColor: isSelected
                                ? 'rgba(139, 92, 246, 0.15)'
                                : 'rgba(30, 41, 59, 0.5)',
                              border: isSelected
                                ? '1px solid #8b5cf6'
                                : '1px solid rgba(255, 255, 255, 0.06)',
                              display: 'flex',
                              flexDirection: 'column',
                              gap: '4px',
                              cursor: 'pointer',
                              transition: 'all 0.15s ease'
                            }}
                          >
                            <div className="flex items-center justify-between">
                              <span style={{ fontWeight: 600, fontSize: '12px', color: isSelected ? '#c084fc' : '#f1f5f9' }}>
                                {opt.label}
                              </span>
                              {isSelected && <Check size={13} className="text-purple-400" />}
                            </div>
                            <span
                              style={{
                                fontSize: '11px',
                                fontFamily: 'var(--font-mono)',
                                color: isSelected ? '#e2e8f0' : '#94a3b8'
                              }}
                            >
                              {opt.example}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </div>

                  {/* Execution Device Hardware Setting */}
                  <div
                    style={{
                      padding: '16px',
                      backgroundColor: 'rgba(15, 23, 42, 0.7)',
                      border: '1px solid #1e293b',
                      borderRadius: '8px'
                    }}
                  >
                    <h4 style={{ fontWeight: 600, color: '#f1f5f9', fontSize: '13px', marginBottom: '4px' }}>
                      Inference Execution Device
                    </h4>
                    <p style={{ fontSize: '12px', color: '#94a3b8', marginBottom: '12px' }}>
                      Toggle between hardware-accelerated GPU execution (Vulkan / VRAM) or CPU processing (System RAM).
                    </p>

                    <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: '12px' }}>
                      {/* GPU Option */}
                      <button
                        onClick={() => handleUpdateDevice('gpu')}
                        style={{
                          padding: '12px 14px',
                          borderRadius: '8px',
                          textAlign: 'left',
                          backgroundColor: aiSettings.executionDevice === 'gpu'
                            ? 'rgba(59, 130, 246, 0.15)'
                            : 'rgba(30, 41, 59, 0.5)',
                          border: aiSettings.executionDevice === 'gpu'
                            ? '1px solid #3b82f6'
                            : '1px solid rgba(255, 255, 255, 0.06)',
                          display: 'flex',
                          alignItems: 'center',
                          gap: '10px',
                          cursor: 'pointer'
                        }}
                      >
                        <div
                          style={{
                            width: '32px',
                            height: '32px',
                            borderRadius: '6px',
                            backgroundColor: 'rgba(59, 130, 246, 0.2)',
                            display: 'flex',
                            alignItems: 'center',
                            justifyContent: 'center',
                            flexShrink: 0
                          }}
                        >
                          <Cpu size={16} className="text-blue-400" />
                        </div>
                        <div>
                          <div className="flex items-center gap-2">
                            <span style={{ fontWeight: 600, color: '#f1f5f9', fontSize: '12px' }}>
                              GPU (Vulkan / VRAM)
                            </span>
                            <span
                              style={{
                                fontSize: '10px',
                                backgroundColor: 'rgba(16, 185, 129, 0.2)',
                                color: '#34d399',
                                padding: '1px 5px',
                                borderRadius: '4px',
                                fontWeight: 700
                              }}
                            >
                              FASTEST
                            </span>
                          </div>
                          <p style={{ fontSize: '11px', color: '#94a3b8', marginTop: '2px' }}>
                            Hardware acceleration using graphics memory
                          </p>
                        </div>
                      </button>

                      {/* CPU Option */}
                      <button
                        onClick={() => handleUpdateDevice('cpu')}
                        style={{
                          padding: '12px 14px',
                          borderRadius: '8px',
                          textAlign: 'left',
                          backgroundColor: aiSettings.executionDevice === 'cpu'
                            ? 'rgba(59, 130, 246, 0.15)'
                            : 'rgba(30, 41, 59, 0.5)',
                          border: aiSettings.executionDevice === 'cpu'
                            ? '1px solid #3b82f6'
                            : '1px solid rgba(255, 255, 255, 0.06)',
                          display: 'flex',
                          alignItems: 'center',
                          gap: '10px',
                          cursor: 'pointer'
                        }}
                      >
                        <div
                          style={{
                            width: '32px',
                            height: '32px',
                            borderRadius: '6px',
                            backgroundColor: 'rgba(148, 163, 184, 0.15)',
                            display: 'flex',
                            alignItems: 'center',
                            justifyContent: 'center',
                            flexShrink: 0
                          }}
                        >
                          <HardDrive size={16} className="text-slate-400" />
                        </div>
                        <div>
                          <div className="flex items-center gap-2">
                            <span style={{ fontWeight: 600, color: '#f1f5f9', fontSize: '12px' }}>
                              CPU (System RAM)
                            </span>
                          </div>
                          <p style={{ fontSize: '11px', color: '#94a3b8', marginTop: '2px' }}>
                            Runs on host CPU threads using main system memory
                          </p>
                        </div>
                      </button>
                    </div>
                  </div>
                </div>
              </div>
            )}

            {/* General Tab */}
            {activeTab === 'general' && (
              <div className="settings-section">
                <div className="settings-section-header">
                  <h3 className="settings-section-title">General Preferences</h3>
                  <p className="settings-section-desc">
                    Application defaults and workspace behavior.
                  </p>
                </div>

                <div className="settings-card-group">
                  <div className="settings-preference-row">
                    <div>
                      <h4 className="settings-preference-title">Live File System Watching</h4>
                      <p className="settings-preference-desc">Automatically detect file additions, renames, and deletions in mounted folders.</p>
                    </div>
                    <span className="badge-active">Enabled</span>
                  </div>

                  <div className="settings-action-card" style={{ marginTop: 12 }}>
                    <div className="settings-action-card-header">
                      <div>
                        <h4 className="settings-card-heading">Windows Explorer preview types</h4>
                        <p className="settings-card-subtext">Choose which formats Nexus claims in Explorer. Changes are applied immediately and are per-user.</p>
                      </div>
                    </div>
                    {explorerGroups.map(group => {
                      const groupStates = group.extensions.map(ext => explorerExtensions.find(item => item.extension === ext));
                      const enabledCount = groupStates.filter(item => item?.enabled).length;
                      const allEnabled = group.supported && enabledCount === group.extensions.length;
                      return <div key={group.name} style={{ marginTop: 12, padding: '10px 0', borderTop: '1px solid rgba(255,255,255,0.06)' }}>
                        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10 }}>
                          <div>
                            <div className="settings-preference-title">{group.name}</div>
                            <div className="settings-preference-desc">{group.supported ? 'Interactive Nexus Explorer handler' : 'In-app preview supported; Explorer handler not available yet'}</div>
                          </div>
                          <button type="button" className={allEnabled ? 'badge-active' : 'badge-inactive'} disabled={!group.supported || explorerExtensionsBusy}
                            onClick={async () => {
                              const current = new Set(explorerExtensions.filter(item => item.enabled).map(item => item.extension));
                              group.extensions.forEach(ext => allEnabled ? current.delete(ext) : current.add(ext));
                              const result = await getAssetAPI()?.setExplorerPreviewExtensions(Array.from(current));
                              if (result) setExplorerExtensions(result);
                            }}>{allEnabled ? 'Enabled' : 'Enable group'}</button>
                        </div>
                        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6, marginTop: 8 }}>
                          {group.extensions.map(ext => {
                            const state = explorerExtensions.find(item => item.extension === ext);
                            const enabled = Boolean(state?.enabled);
                            return <button key={ext} type="button" disabled={!group.supported || explorerExtensionsBusy} className={enabled ? 'badge-active' : 'badge-inactive'}
                              style={{ fontSize: 10, padding: '3px 7px' }} onClick={async () => {
                                setExplorerExtensionsBusy(true);
                                const current = new Set(explorerExtensions.filter(item => item.enabled).map(item => item.extension));
                                if (enabled) current.delete(ext); else current.add(ext);
                                try { const result = await getAssetAPI()?.setExplorerPreviewExtensions(Array.from(current)); if (result) setExplorerExtensions(result); } finally { setExplorerExtensionsBusy(false); }
                              }}>{ext}</button>;
                          })}
                        </div>
                      </div>;
                    })}
                  </div>

                  <div className="settings-preference-row">
                    <div>
                      <h4 className="settings-preference-title">Fast Startup Reconciliation</h4>
                      <p className="settings-preference-desc">Instantly load database on launch and reconcile changes in the background.</p>
                    </div>
                    <span className="badge-active">Enabled</span>
                  </div>

                  <div className="settings-preference-row">
                    <div>
                      <h4 className="settings-preference-title">Explorer preview of downloaded files</h4>
                      <p className="settings-preference-desc">
                        Windows blocks the preview pane for files downloaded from the internet
                        (Mark of the Web). Same warning 3D Viewer showed for some models.
                        Turn this on to preview them anyway, or unblock a single file via
                        Properties → Unblock.
                      </p>
                    </div>
                    <button
                      type="button"
                      className={allowInternetPreviews ? 'badge-active' : 'badge-inactive'}
                      disabled={previewPolicyBusy}
                      onClick={async () => {
                        const api = getAssetAPI();
                        if (!api?.setAllowInternetPreviews) return;
                        setPreviewPolicyBusy(true);
                        const next = !allowInternetPreviews;
                        const ok = await api.setAllowInternetPreviews(next);
                        if (ok) setAllowInternetPreviews(next);
                        setPreviewPolicyBusy(false);
                      }}
                    >
                      {allowInternetPreviews ? 'Allowed' : 'Blocked'}
                    </button>
                  </div>
                </div>
              </div>
            )}

            {/* About Tab */}
            {activeTab === 'about' && (
              <div className="settings-section">
                <div className="settings-section-header">
                  <h3 className="settings-section-title">About Nexus Asset Manager</h3>
                  <p className="settings-section-desc">
                    High-performance 3D & multimedia asset manager for creators, game developers, and artists.
                  </p>
                </div>

                <div className="settings-about-box">
                  <div className="settings-about-row">
                    <span className="text-slate-400">Version:</span>
                    <span className="font-mono text-slate-200">1.0.0 (Production Build)</span>
                  </div>
                  <div className="settings-about-row">
                    <span className="text-slate-400">Architecture:</span>
                    <span className="font-mono text-slate-200">Tauri + SQLite 3 + React Virtualized</span>
                  </div>
                  <div className="settings-about-row">
                    <span className="text-slate-400">Local AI Engine:</span>
                    <span className="font-mono text-purple-300">
                      llama.cpp Vulkan (GGUF vision)
                    </span>
                  </div>
                  <div className="settings-about-row">
                    <span className="text-slate-400">License:</span>
                    <span className="text-slate-200">Proprietary</span>
                  </div>
                </div>
              </div>
            )}
          </div>
        </div>

        {/* Modal Footer */}
        <div className="modal-footer">
          <button className="modal-btn-secondary" onClick={handleRequestClose}>
            Close
          </button>
        </div>

        {showTagExistingPrompt && (
          <div className="confirm-submodal-overlay" onClick={handleSkipTagExisting}>
            <div className="confirm-submodal-card" onClick={(e) => e.stopPropagation()}>
              <div className="confirm-submodal-header">
                <div className="confirm-icon-danger" style={{ backgroundColor: 'rgba(139, 92, 246, 0.15)', borderColor: 'rgba(139, 92, 246, 0.35)' }}>
                  <Tag size={20} className="text-purple-400" />
                </div>
                <div>
                  <h3 className="confirm-title">Generate tags for existing files?</h3>
                  <p className="confirm-desc">
                    Local AI is on. Tag the files already in your library, or only new files going forward?
                  </p>
                </div>
              </div>

              <div className="confirm-body-box">
                <ul className="confirm-list">
                  <li>
                    <strong>{untaggedTaggableCount.toLocaleString()}</strong> untagged image/3D/video
                    {untaggedTaggableCount === 1 ? ' asset is' : ' assets are'} already in the library.
                  </li>
                  <li>Choosing Generate runs in the background and never renames or overwrites files.</li>
                  <li>Choosing Skip only tags files added after this. You can still use Regenerate Tags later.</li>
                </ul>
              </div>

              <div className="confirm-submodal-actions">
                <button className="modal-btn-secondary" onClick={handleSkipTagExisting}>
                  Skip existing files
                </button>
                <button className="modal-btn-primary" onClick={handleConfirmTagExisting}>
                  <Sparkles size={14} />
                  <span>Generate tags ({untaggedTaggableCount.toLocaleString()})</span>
                </button>
              </div>
            </div>
          </div>
        )}

        {/* Clear Database Confirmation Dialog */}
        {showClearConfirm && (
          <div className="confirm-submodal-overlay" onClick={() => !isClearing && setShowClearConfirm(false)}>
            <div className="confirm-submodal-card" onClick={(e) => e.stopPropagation()}>
              <div className="confirm-submodal-header">
                <div className="confirm-icon-danger">
                  <AlertTriangle size={20} className="text-rose-400" />
                </div>
                <div>
                  <h3 className="confirm-title">Clear Entire Database?</h3>
                  <p className="confirm-desc">
                    Are you sure you want to clear the entire library database?
                  </p>
                </div>
              </div>

              <div className="confirm-body-box">
                <ul className="confirm-list">
                  <li>All <strong>{totalAssetsCount.toLocaleString()} indexed assets</strong> will be cleared from the library.</li>
                  <li>All <strong>{totalFoldersCount} mounted folders</strong> will be unmounted.</li>
                  <li>Custom tags, ratings, and color labels will be reset.</li>
                  <li className="text-emerald-400">Your original files on your storage drives will <strong>NOT</strong> be deleted.</li>
                </ul>
              </div>

              <div className="confirm-submodal-actions">
                <button
                  className="modal-btn-secondary"
                  onClick={() => setShowClearConfirm(false)}
                  disabled={isClearing}
                >
                  Cancel
                </button>
                <button
                  className="modal-btn-danger"
                  onClick={handleConfirmClear}
                  disabled={isClearing}
                >
                  {isClearing ? (
                    <>
                      <RefreshCw size={14} className="spin-anim" />
                      <span>Clearing Database...</span>
                    </>
                  ) : (
                    <>
                      <Trash2 size={14} />
                      <span>Yes, Clear Database</span>
                    </>
                  )}
                </button>
              </div>
            </div>
          </div>
        )}

        {/* Delete Model Confirmation Dialog */}
        {showDeleteModelModal && (
          <DeleteModelModal
            isOpen={showDeleteModelModal}
            modelName={
              modelStatus?.modelName ||
              modelOptions.find((o) => o.id === aiSettings.model)?.name ||
              modelOptions[0]?.name ||
              'AI Model'
            }
            diskSizeFormatted={
              modelStatus?.diskSizeFormatted ||
              modelOptions.find((o) => o.id === aiSettings.model)?.sizeFormatted ||
              modelOptions[0]?.sizeFormatted ||
              ''
            }
            onConfirmDelete={handleConfirmDeleteModel}
            onKeepModel={handleKeepModelOnDisk}
            onCancel={() => setShowDeleteModelModal(false)}
          />
        )}

        {/* Error Log Modal */}
        {showErrorLog && (
          <div
            style={{
              position: 'fixed',
              top: 0,
              left: 0,
              right: 0,
              bottom: 0,
              backgroundColor: 'rgba(0, 0, 0, 0.7)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              zIndex: 10000
            }}
            onClick={() => setShowErrorLog(false)}
          >
            <div
              style={{
                backgroundColor: '#0f172a',
                borderRadius: '12px',
                border: '1px solid #1e293b',
                padding: '20px',
                maxWidth: '600px',
                maxHeight: '500px',
                display: 'flex',
                flexDirection: 'column',
                gap: '12px'
              }}
              onClick={(e) => e.stopPropagation()}
            >
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
                <h3 style={{ color: '#f1f5f9', margin: 0 }}>Download Error Log</h3>
                <button
                  onClick={() => setShowErrorLog(false)}
                  style={{
                    background: 'none',
                    border: 'none',
                    cursor: 'pointer',
                    color: '#94a3b8',
                    padding: '4px'
                  }}
                >
                  <X size={18} />
                </button>
              </div>

              <div
                style={{
                  backgroundColor: 'rgba(15, 23, 42, 0.8)',
                  border: '1px solid #1e293b',
                  borderRadius: '6px',
                  padding: '12px',
                  maxHeight: '350px',
                  overflowY: 'auto',
                  fontFamily: 'monospace',
                  fontSize: '11px',
                  color: '#cbd5e1',
                  lineHeight: '1.5',
                  whiteSpace: 'pre-wrap',
                  wordBreak: 'break-word'
                }}
              >
                {errorLog.length === 0 ? (
                  <span style={{ color: '#64748b' }}>No errors logged yet</span>
                ) : (
                  errorLog.map((log, idx) => (
                    <div key={idx}>{log}</div>
                  ))
                )}
              </div>

              <div style={{ display: 'flex', gap: '8px', justifyContent: 'flex-end' }}>
                <button
                  className="modal-btn-secondary"
                  onClick={handleCopyErrorLog}
                  disabled={errorLog.length === 0}
                  style={{
                    fontSize: '12px',
                    padding: '6px 12px',
                    opacity: errorLog.length === 0 ? 0.5 : 1,
                    cursor: errorLog.length === 0 ? 'not-allowed' : 'pointer'
                  }}
                >
                  Copy Log
                </button>
                <button
                  className="btn-danger-outline"
                  onClick={handleClearErrorLog}
                  disabled={errorLog.length === 0}
                  style={{
                    fontSize: '12px',
                    padding: '6px 12px',
                    opacity: errorLog.length === 0 ? 0.5 : 1,
                    cursor: errorLog.length === 0 ? 'not-allowed' : 'pointer'
                  }}
                >
                  Clear Log
                </button>
                <button
                  className="modal-btn-primary"
                  onClick={() => setShowErrorLog(false)}
                  style={{ fontSize: '12px', padding: '6px 12px' }}
                >
                  Close
                </button>
              </div>
            </div>
          </div>
        )}

        {/* Add Custom Model Modal */}
        {showAddCustomModal && (
          <div
            style={{
              position: 'fixed',
              top: 0,
              left: 0,
              right: 0,
              bottom: 0,
              backgroundColor: 'rgba(0, 0, 0, 0.75)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              zIndex: 10001
            }}
            onClick={() => !isAddingModel && setShowAddCustomModal(false)}
          >
            <div
              style={{
                backgroundColor: '#0f172a',
                borderRadius: '12px',
                border: '1px solid #334155',
                padding: '24px',
                width: '640px',
                maxWidth: '94vw',
                maxHeight: '88vh',
                overflowY: 'auto',
                display: 'flex',
                flexDirection: 'column',
                gap: '16px',
                boxShadow: '0 20px 40px rgba(0,0,0,0.5)'
              }}
              onClick={(e) => e.stopPropagation()}
            >
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
                <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
                  <div
                    style={{
                      width: '32px',
                      height: '32px',
                      borderRadius: '6px',
                      backgroundColor: 'rgba(139, 92, 246, 0.2)',
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'center'
                    }}
                  >
                    <Sparkles size={16} className="text-purple-400" />
                  </div>
                  <div>
                    <h3 style={{ color: '#f1f5f9', margin: 0, fontSize: '15px', fontWeight: 600 }}>
                      Add Custom Hugging Face Model
                    </h3>
                    <p style={{ color: '#94a3b8', margin: 0, fontSize: '11px' }}>
                      Search or paste a public GGUF vision-language repo that includes an mmproj file
                    </p>
                  </div>
                </div>
                <button
                  onClick={() => !isAddingModel && setShowAddCustomModal(false)}
                  style={{
                    background: 'none',
                    border: 'none',
                    cursor: 'pointer',
                    color: '#94a3b8',
                    padding: '4px'
                  }}
                >
                  <X size={18} />
                </button>
              </div>

              <div style={{ display: 'flex', flexDirection: 'column', gap: '12px' }}>
                <div>
                  <label style={{ display: 'block', color: '#cbd5e1', fontSize: '12px', fontWeight: 600, marginBottom: '4px' }}>
                    Search compatible models
                  </label>
                  <div style={{ position: 'relative' }}>
                    <Search
                      size={14}
                      style={{ position: 'absolute', left: 10, top: 10, color: '#64748b' }}
                    />
                    <input
                      type="text"
                      placeholder="qwen3-vl, llava, moondream…"
                      value={hfSearchQuery}
                      onChange={(e) => setHfSearchQuery(e.target.value)}
                      style={{
                        width: '100%',
                        boxSizing: 'border-box',
                        backgroundColor: '#1e293b',
                        border: '1px solid #334155',
                        borderRadius: '6px',
                        padding: '8px 12px 8px 30px',
                        color: '#f8fafc',
                        fontSize: '12px',
                        outline: 'none'
                      }}
                    />
                  </div>
                  <p style={{ color: '#64748b', fontSize: '11px', margin: '6px 0 0' }}>
                    Only llama.cpp vision GGUFs with weights + mmproj are listed. Sizes are the files we would download.
                  </p>
                </div>

                <div
                  style={{
                    maxHeight: '220px',
                    overflowY: 'auto',
                    border: '1px solid #1e293b',
                    borderRadius: '8px',
                    backgroundColor: 'rgba(15, 23, 42, 0.8)'
                  }}
                >
                  {isSearchingHf && (
                    <div style={{ display: 'flex', alignItems: 'center', gap: '8px', padding: '12px', color: '#94a3b8', fontSize: '12px' }}>
                      <RefreshCw size={13} className="spin-anim" />
                      Checking Hugging Face for compatible vision GGUFs…
                    </div>
                  )}
                  {!isSearchingHf && hfSearchError && hfSearchResults.length === 0 && (
                    <div style={{ padding: '12px', color: '#f87171', fontSize: '12px' }}>{hfSearchError}</div>
                  )}
                  {!isSearchingHf && hfSearchResults.map((model) => {
                    const selected = customRepoInput.trim() === model.repo;
                    return (
                      <button
                        key={model.repo}
                        type="button"
                        onClick={() => applyCompatibleModel(model)}
                        style={{
                          width: '100%',
                          textAlign: 'left',
                          padding: '10px 12px',
                          backgroundColor: selected ? 'rgba(139, 92, 246, 0.12)' : 'transparent',
                          border: 'none',
                          borderBottom: '1px solid #1e293b',
                          cursor: 'pointer',
                          color: '#e2e8f0'
                        }}
                      >
                        <div style={{ display: 'flex', justifyContent: 'space-between', gap: '12px', alignItems: 'baseline' }}>
                          <span style={{ fontSize: '12.5px', fontWeight: 600, color: selected ? '#c084fc' : '#f1f5f9' }}>
                            {model.name}
                          </span>
                          <span style={{ fontSize: '11px', fontFamily: 'var(--font-mono)', color: '#94a3b8', whiteSpace: 'nowrap' }}>
                            {formatModelBytes(model.totalSizeBytes)}
                          </span>
                        </div>
                        <div style={{ fontSize: '11px', color: '#64748b', fontFamily: 'var(--font-mono)', marginTop: '2px' }}>
                          {model.repo}
                        </div>
                        <div style={{ fontSize: '11px', color: '#94a3b8', marginTop: '4px' }}>
                          {model.quant || 'GGUF'}
                          {model.architecture ? ` • ${model.architecture}` : ''}
                          {` • ${formatCount(model.downloads)} downloads`}
                          {model.likes ? ` • ${formatCount(model.likes)} likes` : ''}
                        </div>
                        {model.warnings?.length > 0 && (
                          <div style={{ fontSize: '10.5px', color: '#fbbf24', marginTop: '4px' }}>
                            {model.warnings[0]}
                          </div>
                        )}
                      </button>
                    );
                  })}
                </div>

                <div>
                  <label style={{ display: 'block', color: '#cbd5e1', fontSize: '12px', fontWeight: 600, marginBottom: '4px' }}>
                    Hugging Face repo or URL <span style={{ color: '#f87171' }}>*</span>
                  </label>
                  <div style={{ display: 'flex', gap: '8px' }}>
                    <input
                      type="text"
                      placeholder="e.g. Qwen/Qwen3-VL-2B-Instruct-GGUF"
                      value={customRepoInput}
                      onChange={(e) => {
                        setCustomRepoInput(e.target.value);
                        setValidationResult(null);
                        setAddError(null);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') {
                          e.preventDefault();
                          void handleValidateRepo();
                        }
                      }}
                      style={{
                        flex: 1,
                        backgroundColor: '#1e293b',
                        border: '1px solid #334155',
                        borderRadius: '6px',
                        padding: '8px 12px',
                        color: '#f8fafc',
                        fontSize: '12px',
                        fontFamily: 'var(--font-mono)',
                        outline: 'none'
                      }}
                    />
                    <button
                      type="button"
                      onClick={handleValidateRepo}
                      disabled={!customRepoInput.trim() || isValidatingRepo}
                      style={{
                        padding: '8px 14px',
                        borderRadius: '6px',
                        backgroundColor: '#3b82f6',
                        color: '#fff',
                        border: 'none',
                        fontSize: '12px',
                        fontWeight: 600,
                        cursor: customRepoInput.trim() && !isValidatingRepo ? 'pointer' : 'not-allowed',
                        opacity: customRepoInput.trim() && !isValidatingRepo ? 1 : 0.6,
                        display: 'flex',
                        alignItems: 'center',
                        gap: '6px'
                      }}
                    >
                      {isValidatingRepo ? <RefreshCw size={13} className="spin-anim" /> : <Check size={13} />}
                      <span>Check</span>
                    </button>
                  </div>
                </div>

                {validationResult && (
                  <div
                    style={{
                      padding: '10px 12px',
                      borderRadius: '6px',
                      backgroundColor: validationResult.success ? 'rgba(16, 185, 129, 0.12)' : 'rgba(239, 68, 68, 0.12)',
                      border: validationResult.success ? '1px solid rgba(16, 185, 129, 0.3)' : '1px solid rgba(239, 68, 68, 0.3)',
                      fontSize: '11.5px',
                      color: validationResult.success ? '#34d399' : '#f87171',
                      display: 'flex',
                      flexDirection: 'column',
                      gap: '6px'
                    }}
                  >
                    <div style={{ display: 'flex', alignItems: 'flex-start', gap: '8px' }}>
                      {validationResult.success ? <CheckCircle2 size={15} /> : <AlertTriangle size={15} />}
                      <span>
                        {validationResult.success
                          ? `Compatible. Will download ${validationResult.quant || 'GGUF'} weights + mmproj (${formatModelBytes(validationResult.totalSizeBytes)}).`
                          : validationResult.error || 'Not compatible with this app.'}
                      </span>
                    </div>
                    {validationResult.success && validationResult.weights && validationResult.mmproj && (
                      <div style={{ color: '#94a3b8', fontFamily: 'var(--font-mono)', fontSize: '11px', paddingLeft: '23px' }}>
                        {validationResult.weights.name} ({formatModelBytes(validationResult.weights.size)})
                        <br />
                        {validationResult.mmproj.name} ({formatModelBytes(validationResult.mmproj.size)})
                        {validationResult.architecture ? ` • ${validationResult.architecture}` : ''}
                      </div>
                    )}
                    {validationResult.success && validationResult.warnings && validationResult.warnings.length > 0 && (
                      <div style={{ color: '#fbbf24', paddingLeft: '23px' }}>
                        {validationResult.warnings.join(' ')}
                      </div>
                    )}
                  </div>
                )}

                <div>
                  <label style={{ display: 'block', color: '#cbd5e1', fontSize: '12px', fontWeight: 600, marginBottom: '4px' }}>
                    Display name
                  </label>
                  <input
                    type="text"
                    placeholder="e.g. Qwen3-VL 4B"
                    value={customNameInput}
                    onChange={(e) => setCustomNameInput(e.target.value)}
                    style={{
                      width: '100%',
                      boxSizing: 'border-box',
                      backgroundColor: '#1e293b',
                      border: '1px solid #334155',
                      borderRadius: '6px',
                      padding: '8px 12px',
                      color: '#f8fafc',
                      fontSize: '12px',
                      outline: 'none'
                    }}
                  />
                </div>

                <div>
                  <label style={{ display: 'block', color: '#cbd5e1', fontSize: '12px', fontWeight: 600, marginBottom: '4px' }}>
                    Description (optional)
                  </label>
                  <input
                    type="text"
                    placeholder="Shown on the model card in Settings"
                    value={customDescInput}
                    onChange={(e) => setCustomDescInput(e.target.value)}
                    style={{
                      width: '100%',
                      boxSizing: 'border-box',
                      backgroundColor: '#1e293b',
                      border: '1px solid #334155',
                      borderRadius: '6px',
                      padding: '8px 12px',
                      color: '#f8fafc',
                      fontSize: '12px',
                      outline: 'none'
                    }}
                  />
                </div>

                {addError && (
                  <div style={{ color: '#f87171', fontSize: '11.5px' }}>
                    {addError}
                  </div>
                )}
              </div>

              <div style={{ display: 'flex', gap: '8px', justifyContent: 'flex-end', marginTop: '4px' }}>
                <button
                  className="modal-btn-secondary"
                  onClick={() => setShowAddCustomModal(false)}
                  disabled={isAddingModel}
                  style={{ fontSize: '12px', padding: '8px 14px' }}
                >
                  Cancel
                </button>
                <button
                  className="modal-btn-primary"
                  onClick={handleAddCustomModel}
                  disabled={!validationResult?.success || isAddingModel}
                  style={{
                    fontSize: '12px',
                    padding: '8px 16px',
                    display: 'flex',
                    alignItems: 'center',
                    gap: '6px',
                    opacity: validationResult?.success && !isAddingModel ? 1 : 0.55,
                    cursor: validationResult?.success && !isAddingModel ? 'pointer' : 'not-allowed'
                  }}
                >
                  {isAddingModel ? (
                    <>
                      <RefreshCw size={13} className="spin-anim" />
                      <span>Adding Model...</span>
                    </>
                  ) : (
                    <>
                      <Plus size={14} />
                      <span>Add & Select Model</span>
                    </>
                  )}
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
