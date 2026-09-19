import React, { useState, useEffect, useRef, useCallback, startTransition } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { getAssetAPI } from '../lib/assetApi';
import { 
  Sparkles, 
  X, 
  Cpu, 
  Activity, 
  Save, 
  Check, 
  RefreshCw, 
  CheckCheck, 
  Box, 
  ArrowRight,
  Zap,
  HardDrive,
  Square
} from 'lucide-react';
import { Asset } from '../types/asset';
import { NameFormatStyle } from '../utils/nameFormatter';
import {
  unloadAIVisionModel,
  AISystemUsage
} from '../services/aiVisionService';
import { loadLocalAISettings, AI_MODEL_OPTIONS } from '../services/settingsService';
import { nameQueue, type NameJobUpdate } from '../services/nameQueue';
import { useOccludeNativeViewport } from '../utils/hwndOcclusion';

interface AINameSuggestionModalProps {
  isOpen: boolean;
  onClose: () => void;
  assets: Asset[];
  namingCase: NameFormatStyle;
  executionDevice: 'gpu' | 'cpu';
  onRenameAsset: (assetId: string, newName: string) => Promise<boolean | any> | void;
}

interface ItemRowState {
  asset: Asset;
  currentInputName: string;
  savedName: string;
  thumbnailUrl: string;
  suggestions: string[];
  isLoading: boolean;
  isSaving: boolean;
  isSavedJustNow: boolean;
  autoRenamedNotice?: string;
  error?: string;
}

export const AINameSuggestionModal: React.FC<AINameSuggestionModalProps> = ({
  isOpen,
  onClose,
  assets,
  namingCase,
  executionDevice,
  onRenameAsset
}) => {
  const [items, setItems] = useState<ItemRowState[]>([]);
  const [systemStats, setSystemStats] = useState<AISystemUsage | null>(null);
  const [isGeneratingAll, setIsGeneratingAll] = useState(false);
  const [generationIteration, setGenerationIteration] = useState(0);
  const isMountedRef = useRef(true);
  const enqueueTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
      if (enqueueTimerRef.current != null) {
        clearTimeout(enqueueTimerRef.current);
        enqueueTimerRef.current = null;
      }
    };
  }, []);

  const handleStopGeneration = useCallback(() => {
    if (enqueueTimerRef.current != null) {
      clearTimeout(enqueueTimerRef.current);
      enqueueTimerRef.current = null;
    }
    nameQueue.stop();
    setIsGeneratingAll(false);
    setItems((prev) =>
      prev.map((row) =>
        row.isLoading
          ? {
              ...row,
              isLoading: false,
              error: row.suggestions.length === 0 ? 'Generation stopped' : undefined
            }
          : row
      )
    );
  }, []);

  const handleClose = useCallback(() => {
    // Leave the queue running so names keep generating in the jobs panel.
    if (!nameQueue.hasPendingWork()) {
      unloadAIVisionModel().catch(() => {});
    }
    onClose();
  }, [onClose]);

  useOccludeNativeViewport(isOpen);

  // Escape key handler
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && isOpen) {
        handleClose();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [isOpen, handleClose]);

  const queueAssets = useCallback((targetAssets: Asset[], iter: number = 0) => {
    if (!targetAssets || targetAssets.length === 0) {
      setItems([]);
      return;
    }

    const validAssets = targetAssets.filter((a) => Boolean(a && a.id && a.name));
    if (validAssets.length === 0) {
      setItems([]);
      return;
    }

    setItems(
      validAssets.map((asset) => ({
        asset,
        currentInputName: asset.name,
        savedName: asset.name,
        thumbnailUrl: asset.thumbnailUrl || '',
        suggestions: [],
        isLoading: true,
        isSaving: false,
        isSavedJustNow: false
      }))
    );
    setIsGeneratingAll(true);
    // Enqueue after paint so opening the modal with a large selection does not
    // compete with the first frame for the UI thread.
    if (enqueueTimerRef.current != null) clearTimeout(enqueueTimerRef.current);
    enqueueTimerRef.current = setTimeout(() => {
      enqueueTimerRef.current = null;
      nameQueue.enqueueBatch(validAssets, namingCase, iter);
    }, 0);
  }, [namingCase]);

  useEffect(() => {
    const pending = new Map<string, NameJobUpdate>();
    let generating = false;
    let flushTimer: ReturnType<typeof setTimeout> | null = null;

    const flush = () => {
      flushTimer = null;
      const updates = Array.from(pending.values());
      pending.clear();
      const generatingNow = generating;
      startTransition(() => {
        if (updates.length > 0) {
          setItems((prev) => {
            const indexById = new Map<string, number>();
            for (let i = 0; i < prev.length; i++) indexById.set(prev[i].asset.id, i);
            let next: ItemRowState[] | null = null;
            for (const update of updates) {
              const idx = indexById.get(update.assetId);
              if (idx == null) continue;
              if (!next) next = prev.slice();
              const row = next[idx];
              if (update.status === 'running') {
                next[idx] = { ...row, isLoading: true, error: undefined };
              } else if (update.status === 'completed') {
                next[idx] = {
                  ...row,
                  suggestions: update.suggestions || [],
                  isLoading: false,
                  error: undefined
                };
              } else if (update.status === 'failed') {
                next[idx] = {
                  ...row,
                  isLoading: false,
                  error: update.error || 'AI vision analysis failed'
                };
              }
            }
            return next || prev;
          });
        }
        setIsGeneratingAll((prev) => (prev === generatingNow ? prev : generatingNow));
      });
    };

    const unsubscribe = nameQueue.subscribe((update) => {
      generating = update.generating;
      if (update.assetId) pending.set(update.assetId, update);
      if (flushTimer == null) flushTimer = setTimeout(flush, 50);
    });
    return () => {
      unsubscribe();
      if (flushTimer != null) clearTimeout(flushTimer);
    };
  }, []);

  useEffect(() => {
    if (isOpen && assets.length > 0) {
      queueAssets(assets);
    } else if (!isOpen) {
      setItems([]);
    }
  }, [isOpen, assets, queueAssets]);

  // System Resource monitoring poll — skip the interval while generating so we
  // don't add extra IPC/setState on top of each name result.
  useEffect(() => {
    if (!isOpen) return;

    const fetchStats = async () => {
      const api = getAssetAPI();
      if (api?.aiGetSystemStats) {
        try {
          const stats = await api.aiGetSystemStats(executionDevice);
          if (isMountedRef.current && stats) {
            setSystemStats(stats);
          }
        } catch {
          // Ignore stats errors
        }
      } else {
        const isGpu = executionDevice === 'gpu';
        setSystemStats({
          device: executionDevice,
          deviceName: isGpu ? 'Vulkan GPU' : 'Host CPU Architecture',
          usagePercent: isGpu ? 38 : 28,
          memoryUsedGB: isGpu ? 3.4 : 9.1,
          memoryTotalGB: isGpu ? 8.0 : 16.0,
          memoryPercent: isGpu ? 42 : 57
        });
      }
    };

    fetchStats();
    if (isGeneratingAll) return;
    const interval = setInterval(fetchStats, 2500);
    return () => clearInterval(interval);
  }, [isOpen, executionDevice, isGeneratingAll]);

  const listParentRef = useRef<HTMLDivElement>(null);
  const rowVirtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => listParentRef.current,
    estimateSize: () => 118,
    overscan: 8
  });

  if (!isOpen) return null;

  const handleSaveName = async (assetId: string, nameToSave?: string) => {
    const item = items.find((it) => it.asset.id === assetId);
    if (!item) return;

    const finalName = (nameToSave || item.currentInputName).trim();
    if (!finalName || finalName === item.savedName) return;

    setItems((prev) =>
      prev.map((it) => (it.asset.id === assetId ? { ...it, isSaving: true } : it))
    );

    try {
      const result: any = await onRenameAsset(assetId, finalName);
      const updatedAsset = (result && typeof result === 'object' && result.id) ? result : { ...item.asset, name: finalName };
      const actualSavedName = result?.name || updatedAsset.name || finalName;
      const wasAutoNumbered = Boolean(result?.autoRenamed) || (actualSavedName !== finalName);
      const autoNotice = wasAutoNumbered
        ? `"${finalName}" already exists — auto-numbered to ${actualSavedName}`
        : undefined;

      setItems((prev) =>
        prev.map((it) =>
          it.asset.id === assetId
            ? {
                ...it,
                asset: updatedAsset,
                savedName: actualSavedName,
                currentInputName: actualSavedName,
                isSaving: false,
                isSavedJustNow: true,
                autoRenamedNotice: autoNotice,
                error: undefined
              }
            : it
        )
      );

      // Clear the "saved" animation badge after 4.5s
      setTimeout(() => {
        if (isMountedRef.current) {
          setItems((prev) =>
            prev.map((it) => (it.asset.id === updatedAsset.id || it.asset.id === assetId ? { ...it, isSavedJustNow: false, autoRenamedNotice: undefined } : it))
          );
        }
      }, 4500);
    } catch (err: any) {
      setItems((prev) =>
        prev.map((it) =>
          it.asset.id === assetId
            ? { ...it, isSaving: false, error: err?.message || 'Rename failed' }
            : it
        )
      );
    }
  };

  const handleSuggestionClick = (assetId: string, suggestion: string) => {
    // Populate input and immediately call save button
    setItems((prev) =>
      prev.map((it) =>
        it.asset.id === assetId ? { ...it, currentInputName: suggestion } : it
      )
    );
    handleSaveName(assetId, suggestion);
  };

  const handleApplyAllFirstSuggestions = async () => {
    for (const item of items) {
      if (item.suggestions.length > 0) {
        const first = item.suggestions[0];
        if (first && first !== item.savedName) {
          await handleSaveName(item.asset.id, first);
        }
      }
    }
  };

  const handleRegenerateAll = () => {
    const nextIter = generationIteration + 1;
    setGenerationIteration(nextIter);
    queueAssets(items.map((it) => it.asset), nextIter);
  };

  const isGpu = executionDevice === 'gpu';
  const memLabel = isGpu ? 'VRAM in use' : 'RAM in use';
  const procLabel = isGpu ? 'GPU usage' : 'CPU usage';

  const memUsed = systemStats?.memoryUsedGB ?? (isGpu ? 3.2 : 8.4);
  const memTotal = systemStats?.memoryTotalGB ?? (isGpu ? 8.0 : 16.0);
  const memPercent = systemStats?.memoryPercent ?? Math.round((memUsed / memTotal) * 100);
  const procPercent = systemStats?.usagePercent ?? (isGpu ? 35 : 28);

  const totalRenamedCount = items.filter((it) => it.savedName !== it.asset.name).length;

  return (
    <div className="modal-overlay" onClick={handleClose}>
      <div
        className="modal-container"
        style={{
          width: '1410px',
          maxWidth: '96vw',
          height: '960px',
          maxHeight: '94vh',
          display: 'flex',
          flexDirection: 'column'
        }}
        onClick={(e) => e.stopPropagation()}
      >
        {/* Modal Header */}
        <div className="modal-header" style={{ padding: '14px 20px' }}>
          <div className="modal-title-group">
            <div
              className="modal-icon-badge"
              style={{
                background: 'linear-gradient(135deg, rgba(139, 92, 246, 0.2), rgba(59, 130, 246, 0.2))',
                borderColor: 'rgba(139, 92, 246, 0.4)'
              }}
            >
              <Sparkles size={18} className="text-purple-400" />
            </div>
            <div>
              <div className="flex items-center gap-2">
                <h2 className="modal-title">AI 3D File Name Suggestions</h2>
                <span
                  style={{
                    fontSize: '11px',
                    fontWeight: 600,
                    padding: '2px 8px',
                    borderRadius: '12px',
                    backgroundColor: 'rgba(139, 92, 246, 0.15)',
                    color: '#c084fc',
                    border: '1px solid rgba(139, 92, 246, 0.3)'
                  }}
                >
                  {(() => {
                    // Only one built-in model ships now —
                    // look it up from the placeholder catalog rather than hardcoding per-id
                    // checks, so this stays correct if a custom model is selected too.
                    const mId = loadLocalAISettings().model;
                    const known = AI_MODEL_OPTIONS.find((o) => o.id === mId);
                    return known?.name || mId.split('/').pop() || mId;
                  })()} • {isGpu ? 'GPU (Vulkan)' : 'CPU'}
                </span>
                <span
                  style={{
                    fontSize: '11px',
                    color: '#94a3b8',
                    backgroundColor: 'rgba(255, 255, 255, 0.05)',
                    padding: '2px 7px',
                    borderRadius: '6px'
                  }}
                >
                  Format: {namingCase}
                </span>
              </div>
              <p className="modal-subtitle">
                {isGeneratingAll
                  ? `Generating names… ${items.filter((it) => !it.isLoading && (it.suggestions.length > 0 || it.error)).length} / ${items.length} done`
                  : 'Visual AI classification from asset thumbnails / 3-angle geometry capture'}
              </p>
            </div>
          </div>

          <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
            {isGeneratingAll && (
              <button
                type="button"
                onClick={handleStopGeneration}
                style={{
                  display: 'inline-flex',
                  alignItems: 'center',
                  gap: '6px',
                  padding: '5px 11px',
                  borderRadius: '6px',
                  backgroundColor: 'rgba(239, 68, 68, 0.15)',
                  border: '1px solid rgba(239, 68, 68, 0.4)',
                  color: '#f87171',
                  fontSize: '12px',
                  fontWeight: 600,
                  cursor: 'pointer',
                  transition: 'all 0.15s ease'
                }}
                onMouseEnter={(e) => {
                  e.currentTarget.style.backgroundColor = 'rgba(239, 68, 68, 0.25)';
                  e.currentTarget.style.borderColor = 'rgba(239, 68, 68, 0.6)';
                }}
                onMouseLeave={(e) => {
                  e.currentTarget.style.backgroundColor = 'rgba(239, 68, 68, 0.15)';
                  e.currentTarget.style.borderColor = 'rgba(239, 68, 68, 0.4)';
                }}
                title="Stop AI Suggestion Generation"
              >
                <Square size={11} fill="#f87171" />
                <span>Stop</span>
              </button>
            )}

            <button
              className="modal-close-btn"
              onClick={handleClose}
              title="Close Suggestions (Unloads AI Model)"
            >
              <X size={16} />
            </button>
          </div>
        </div>

        {/* Hardware Resource Usage Monitor Bar */}
        <div
          style={{
            padding: '10px 20px',
            backgroundColor: 'rgba(15, 23, 42, 0.7)',
            borderBottom: '1px solid #1e293b',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: '20px'
          }}
        >
          <div className="flex items-center gap-2" style={{ minWidth: '170px' }}>
            <Activity size={15} className="text-purple-400" />
            <span style={{ fontSize: '12px', fontWeight: 600, color: '#cbd5e1' }}>
              System Resources
            </span>
            <span style={{ fontSize: '11px', color: '#64748b' }}>
              ({systemStats?.deviceName || (isGpu ? 'Vulkan GPU' : 'System CPU')})
            </span>
          </div>

          <div
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: '24px',
              flex: 1,
              justifyContent: 'flex-end'
            }}
          >
            {/* Memory Bar (VRAM or RAM) */}
            <div style={{ display: 'flex', alignItems: 'center', gap: '10px', minWidth: '240px' }}>
              <div style={{ display: 'flex', alignItems: 'center', gap: '5px', width: '85px' }}>
                <HardDrive size={13} className="text-blue-400" />
                <span style={{ fontSize: '11px', color: '#94a3b8' }}>{memLabel}:</span>
              </div>
              <div
                style={{
                  flex: 1,
                  height: '8px',
                  backgroundColor: 'rgba(30, 41, 59, 0.8)',
                  borderRadius: '4px',
                  overflow: 'hidden',
                  position: 'relative'
                }}
              >
                <div
                  style={{
                    height: '100%',
                    width: `${Math.min(100, Math.max(0, memPercent))}%`,
                    background: 'linear-gradient(90deg, #3b82f6, #60a5fa)',
                    borderRadius: '4px',
                    transition: 'width 0.4s ease'
                  }}
                />
              </div>
              <span
                style={{
                  fontSize: '11px',
                  fontFamily: 'var(--font-mono)',
                  color: '#e2e8f0',
                  width: '95px',
                  textAlign: 'right'
                }}
              >
                {memUsed} / {memTotal} GB
              </span>
            </div>

            {/* Processor Bar (GPU or CPU) */}
            <div style={{ display: 'flex', alignItems: 'center', gap: '10px', minWidth: '200px' }}>
              <div style={{ display: 'flex', alignItems: 'center', gap: '5px', width: '80px' }}>
                <Cpu size={13} className="text-purple-400" />
                <span style={{ fontSize: '11px', color: '#94a3b8' }}>{procLabel}:</span>
              </div>
              <div
                style={{
                  flex: 1,
                  height: '8px',
                  backgroundColor: 'rgba(30, 41, 59, 0.8)',
                  borderRadius: '4px',
                  overflow: 'hidden',
                  position: 'relative'
                }}
              >
                <div
                  style={{
                    height: '100%',
                    width: `${Math.min(100, Math.max(0, procPercent))}%`,
                    background: 'linear-gradient(90deg, #8b5cf6, #a855f7)',
                    borderRadius: '4px',
                    transition: 'width 0.4s ease'
                  }}
                />
              </div>
              <span
                style={{
                  fontSize: '11px',
                  fontFamily: 'var(--font-mono)',
                  color: '#e2e8f0',
                  width: '45px',
                  textAlign: 'right'
                }}
              >
                {procPercent}%
              </span>
            </div>
          </div>
        </div>

        {/* Modal Main List / Table */}
        <div
          style={{
            flex: 1,
            minHeight: 0,
            display: 'flex',
            flexDirection: 'column',
            backgroundColor: '#0a0f1d'
          }}
        >
          {items.length === 0 ? (
            <div
              style={{
                display: 'flex',
                flexDirection: 'column',
                alignItems: 'center',
                justifyContent: 'center',
                padding: '60px 20px',
                textAlign: 'center'
              }}
            >
              <div
                style={{
                  width: '56px',
                  height: '56px',
                  borderRadius: '12px',
                  backgroundColor: 'rgba(139, 92, 246, 0.1)',
                  border: '1px solid rgba(139, 92, 246, 0.2)',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                  marginBottom: '16px'
                }}
              >
                <Sparkles size={24} className="text-purple-400" />
              </div>
              <h3 style={{ color: '#f1f5f9', fontSize: '15px', fontWeight: 600, margin: '0 0 6px 0' }}>
                No Assets Available For Suggestion
              </h3>
              <p style={{ color: '#94a3b8', fontSize: '12px', maxWidth: '400px', margin: '0 0 20px 0', lineHeight: 1.5 }}>
                Select one or more 3D assets or files in your library, then right-click and choose "Suggest File Name (AI)".
              </p>
              <button
                className="modal-btn-secondary"
                onClick={handleClose}
                style={{ fontSize: '12px', padding: '6px 16px' }}
              >
                Close
              </button>
            </div>
          ) : (
            <>
              {/* Table Header */}
              <div
                style={{
                  display: 'grid',
                  gridTemplateColumns: '96px 380px 1fr',
                  gap: '18px',
                  padding: '16px 32px 10px 32px',
                  borderBottom: '1px solid #1e293b',
                  fontSize: '11px',
                  fontWeight: 700,
                  textTransform: 'uppercase',
                  letterSpacing: '0.05em',
                  color: '#64748b',
                  flexShrink: 0
                }}
              >
                <div>Thumbnail</div>
                <div>Current File Name (Editable)</div>
                <div>AI Suggestions (Click pill to apply & save)</div>
              </div>

              <div
                ref={listParentRef}
                style={{
                  flex: 1,
                  overflowY: 'auto',
                  padding: '10px 20px 16px 20px'
                }}
              >
              {/* Asset Rows (virtualized so hundreds of files don't freeze the modal) */}
              <div
                style={{
                  height: `${rowVirtualizer.getTotalSize()}px`,
                  position: 'relative'
                }}
              >
            {rowVirtualizer.getVirtualItems().map((virtualRow) => {
              const row = items[virtualRow.index];
              if (!row) return null;
              const ext = row.asset.extension.toUpperCase().replace('.', '') || '3D';
              const isModified = row.currentInputName !== row.savedName;

              return (
                <div
                  key={row.asset.id}
                  data-index={virtualRow.index}
                  ref={rowVirtualizer.measureElement}
                  style={{
                    position: 'absolute',
                    top: 0,
                    left: 0,
                    width: '100%',
                    transform: `translateY(${virtualRow.start}px)`,
                    display: 'grid',
                    gridTemplateColumns: '96px 380px 1fr',
                    gap: '18px',
                    alignItems: 'center',
                    padding: '14px',
                    marginBottom: '10px',
                    boxSizing: 'border-box',
                    backgroundColor: 'rgba(19, 25, 39, 0.75)',
                    border: row.isSavedJustNow
                      ? '1px solid #10b981'
                      : isModified
                      ? '1px solid rgba(59, 130, 246, 0.4)'
                      : '1px solid rgba(30, 41, 59, 0.8)',
                    borderRadius: '8px',
                    transition: 'all 0.2s ease',
                    boxShadow: row.isSavedJustNow ? '0 0 12px rgba(16, 185, 129, 0.2)' : 'none'
                  }}
                >
                  {/* Column 1: Thumbnail Preview */}
                  <div
                    style={{
                      width: '80px',
                      height: '80px',
                      borderRadius: '6px',
                      backgroundColor: '#111726',
                      border: '1px solid #1e293b',
                      overflow: 'hidden',
                      position: 'relative',
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'center',
                      flexShrink: 0
                    }}
                  >
                    {row.thumbnailUrl ? (
                      <img
                        src={row.thumbnailUrl}
                        alt={row.asset.name}
                        style={{
                          width: '100%',
                          height: '100%',
                          objectFit: 'contain'
                        }}
                      />
                    ) : (
                      <Box size={24} className="text-slate-500" />
                    )}

                    <span
                      style={{
                        position: 'absolute',
                        bottom: '2px',
                        right: '2px',
                        fontSize: '9px',
                        fontWeight: 700,
                        backgroundColor: 'rgba(15, 23, 42, 0.85)',
                        color: '#93c5fd',
                        padding: '1px 4px',
                        borderRadius: '3px',
                        border: '1px solid rgba(59, 130, 246, 0.3)'
                      }}
                    >
                      {ext}
                    </span>
                  </div>

                  {/* Column 2: Current Name Input + Save Button */}
                  <div>
                    <div style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
                      <input
                        type="text"
                        value={row.currentInputName}
                        onChange={(e) => {
                          const val = e.target.value;
                          setItems((prev) =>
                            prev.map((it) =>
                              it.asset.id === row.asset.id ? { ...it, currentInputName: val } : it
                            )
                          );
                        }}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') {
                            handleSaveName(row.asset.id);
                          }
                        }}
                        style={{
                          flex: 1,
                          backgroundColor: '#0a0f1d',
                          border: isModified
                            ? '1px solid #3b82f6'
                            : '1px solid #263147',
                          borderRadius: '6px',
                          padding: '7px 10px',
                          color: '#f8fafc',
                          fontSize: '12px',
                          fontFamily: 'var(--font-mono)',
                          outline: 'none'
                        }}
                        placeholder="File name with extension..."
                      />

                      <button
                        onClick={() => handleSaveName(row.asset.id)}
                        disabled={row.isSaving || !isModified}
                        title={row.isSavedJustNow ? 'Saved!' : 'Save / Rename'}
                        style={{
                          width: '32px',
                          height: '32px',
                          borderRadius: '6px',
                          backgroundColor: row.isSavedJustNow
                            ? '#10b981'
                            : isModified
                            ? '#3b82f6'
                            : 'rgba(30, 41, 59, 0.5)',
                          color: '#fff',
                          display: 'flex',
                          alignItems: 'center',
                          justifyContent: 'center',
                          flexShrink: 0,
                          cursor: isModified ? 'pointer' : 'default',
                          opacity: !isModified && !row.isSavedJustNow ? 0.5 : 1,
                          transition: 'all 0.2s'
                        }}
                      >
                        {row.isSaving ? (
                          <RefreshCw size={14} className="spin-anim" />
                        ) : row.isSavedJustNow ? (
                          <Check size={15} />
                        ) : (
                          <Save size={14} />
                        )}
                      </button>
                    </div>

                    <div
                      style={{
                        marginTop: '4px',
                        fontSize: '11px',
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'space-between'
                      }}
                    >
                      <span className="truncate" style={{ color: '#64748b', maxWidth: '300px' }}>
                        Orig: {row.asset.name}
                      </span>

                      {row.isSavedJustNow && (
                        <div style={{ display: 'flex', alignItems: 'center', gap: '6px', flexWrap: 'wrap' }}>
                          <span style={{ color: '#34d399', fontWeight: 600, fontSize: '11px' }}>
                            ✓ Renamed & Saved
                          </span>
                          {row.autoRenamedNotice && (
                            <span
                              style={{
                                color: '#fb923c',
                                fontWeight: 500,
                                fontSize: '10.5px',
                                backgroundColor: 'rgba(251, 146, 60, 0.1)',
                                padding: '1px 6px',
                                borderRadius: '4px',
                                border: '1px solid rgba(251, 146, 60, 0.25)'
                              }}
                            >
                              {row.autoRenamedNotice}
                            </span>
                          )}
                        </div>
                      )}
                    </div>
                  </div>

                  {/* Column 3: Name Suggestions Pills */}
                  <div>
                    {row.isLoading ? (
                      <div className="flex items-center gap-2" style={{ color: '#c084fc', fontSize: '12px' }}>
                        <RefreshCw size={14} className="spin-anim text-purple-400" />
                        <span>Analyzing 3D shape & generating suggestions...</span>
                      </div>
                    ) : row.error ? (
                      <span style={{ color: '#f87171', fontSize: '12px' }}>
                        {row.error}
                      </span>
                    ) : row.suggestions.length > 0 ? (
                      <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px' }}>
                        {row.suggestions.map((suggestion, sIdx) => {
                          const isCurrent = row.currentInputName === suggestion;
                          const isSavedThis = row.savedName === suggestion;

                          return (
                            <button
                              key={sIdx}
                              onClick={() => handleSuggestionClick(row.asset.id, suggestion)}
                              title={`Click to set & save as: ${suggestion}`}
                              style={{
                                display: 'inline-flex',
                                alignItems: 'center',
                                gap: '6px',
                                padding: '5px 10px',
                                borderRadius: '6px',
                                fontSize: '12px',
                                fontFamily: 'var(--font-mono)',
                                backgroundColor: isSavedThis
                                  ? 'rgba(16, 185, 129, 0.15)'
                                  : isCurrent
                                  ? 'rgba(59, 130, 246, 0.2)'
                                  : 'rgba(30, 41, 59, 0.8)',
                                color: isSavedThis
                                  ? '#34d399'
                                  : isCurrent
                                  ? '#93c5fd'
                                  : '#e2e8f0',
                                border: isSavedThis
                                  ? '1px solid rgba(16, 185, 129, 0.4)'
                                  : isCurrent
                                  ? '1px solid rgba(59, 130, 246, 0.5)'
                                  : '1px solid rgba(255, 255, 255, 0.08)',
                                cursor: 'pointer',
                                transition: 'all 0.15s ease'
                              }}
                              onMouseEnter={(e) => {
                                if (!isSavedThis) {
                                  e.currentTarget.style.backgroundColor = 'rgba(139, 92, 246, 0.2)';
                                  e.currentTarget.style.borderColor = 'rgba(139, 92, 246, 0.4)';
                                }
                              }}
                              onMouseLeave={(e) => {
                                if (!isSavedThis) {
                                  e.currentTarget.style.backgroundColor = isCurrent
                                    ? 'rgba(59, 130, 246, 0.2)'
                                    : 'rgba(30, 41, 59, 0.8)';
                                  e.currentTarget.style.borderColor = isCurrent
                                    ? 'rgba(59, 130, 246, 0.5)'
                                    : 'rgba(255, 255, 255, 0.08)';
                                }
                              }}
                            >
                              {isSavedThis ? (
                                <Check size={12} className="text-emerald-400" />
                              ) : (
                                <Zap size={11} className="text-purple-400" />
                              )}
                              <span>{suggestion}</span>
                            </button>
                          );
                        })}
                      </div>
                    ) : (
                      <span style={{ color: '#64748b', fontSize: '12px' }}>
                        No suggestions generated
                      </span>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
              </div>
          </>
        )}
        </div>

        {/* Modal Footer */}
        <div
          className="modal-footer"
          style={{
            display: 'flex',
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'space-between',
            padding: '14px 20px',
            backgroundColor: '#090e1a',
            borderTop: '1px solid #1e293b',
            flexWrap: 'nowrap'
          }}
        >
          {/* Left: Highlighted 3D File Count and Renamed Status */}
          <div style={{ display: 'flex', alignItems: 'center', gap: '8px', flexShrink: 0 }}>
            <span
              style={{
                display: 'inline-flex',
                alignItems: 'center',
                justifyContent: 'center',
                minWidth: '24px',
                height: '24px',
                padding: '0 7px',
                borderRadius: '12px',
                backgroundColor: 'rgba(59, 130, 246, 0.18)',
                border: '1px solid rgba(59, 130, 246, 0.4)',
                color: '#60a5fa',
                fontFamily: 'var(--font-mono)',
                fontSize: '12px',
                fontWeight: 700
              }}
            >
              {items.length}
            </span>
            <span style={{ fontSize: '13px', color: '#94a3b8', fontWeight: 500 }}>
              3D {items.length === 1 ? 'file' : 'files'}
            </span>
            {totalRenamedCount > 0 && (
              <span
                style={{
                  fontSize: '11px',
                  backgroundColor: 'rgba(16, 185, 129, 0.15)',
                  border: '1px solid rgba(16, 185, 129, 0.3)',
                  color: '#34d399',
                  padding: '2px 8px',
                  borderRadius: '10px',
                  fontWeight: 600,
                  marginLeft: '4px'
                }}
              >
                {totalRenamedCount} renamed
              </span>
            )}
          </div>

          {/* Right: Action Buttons in a strict horizontal row */}
          <div
            style={{
              display: 'flex',
              flexDirection: 'row',
              alignItems: 'center',
              gap: '10px',
              flexShrink: 0,
              flexWrap: 'nowrap'
            }}
          >
            {isGeneratingAll ? (
              <button
                type="button"
                onClick={handleStopGeneration}
                style={{
                  display: 'inline-flex',
                  alignItems: 'center',
                  gap: '6px',
                  whiteSpace: 'nowrap',
                  padding: '6px 14px',
                  borderRadius: '6px',
                  backgroundColor: 'rgba(239, 68, 68, 0.15)',
                  border: '1px solid rgba(239, 68, 68, 0.4)',
                  color: '#f87171',
                  fontSize: '12px',
                  fontWeight: 600,
                  cursor: 'pointer'
                }}
              >
                <Square size={12} fill="#f87171" />
                <span>Stop Generation</span>
              </button>
            ) : (
              <button
                type="button"
                className="modal-btn-secondary"
                onClick={handleRegenerateAll}
                style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', whiteSpace: 'nowrap' }}
              >
                <RefreshCw size={13} />
                <span>Regenerate All</span>
              </button>
            )}

            {items.length > 1 && (
              <button
                type="button"
                className="modal-btn-secondary"
                onClick={handleApplyAllFirstSuggestions}
                disabled={isGeneratingAll}
                style={{
                  borderColor: 'rgba(139, 92, 246, 0.4)',
                  color: '#c084fc',
                  display: 'inline-flex',
                  alignItems: 'center',
                  gap: '6px',
                  whiteSpace: 'nowrap'
                }}
              >
                <CheckCheck size={14} />
                <span>Apply 1st Suggestions to All</span>
              </button>
            )}

            <button
              type="button"
              className="modal-btn-primary"
              onClick={handleClose}
              style={{
                display: 'inline-flex',
                alignItems: 'center',
                gap: '6px',
                whiteSpace: 'nowrap',
                padding: '6px 16px'
              }}
            >
              <span>Done</span>
              <ArrowRight size={14} />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
