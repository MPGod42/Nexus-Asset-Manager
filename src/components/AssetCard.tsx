import React, { memo, useState, useEffect, useRef } from 'react';
import { getAssetAPI } from '../lib/assetApi';
import { createPortal } from 'react-dom';
import { Asset, ViewMode } from '../types/asset';
import { toAssetUrl } from '../utils/assetUrl';
import { thumbnailQueue } from '../services/thumbnailService';
import { autoTagQueue, AUTO_TAG_SUPPORTED_CATEGORIES } from '../services/autoTagService';
import { 
  Box, 
  Image as ImageIcon, 
  Film, 
  Music, 
  FileText, 
  Type, 
  Code, 
  Archive, 
  FileQuestion,
  Star,
  Heart,
  ExternalLink,
  FolderOpen,
  Copy,
  Sparkles,
  Layers,
  RefreshCw,
  Edit2,
  Trash2,
  Tag
} from 'lucide-react';

import { loadLocalAISettings } from '../services/settingsService';

interface AssetCardProps {
  asset: Asset;
  isSelected: boolean;
  selectedCount?: number;
  selectedAssets?: Asset[];
  onSelect: (asset: Asset, e: React.MouseEvent) => void;
  onContextMenuSelect?: (asset: Asset) => void;
  onDoubleClick?: (asset: Asset) => void;
  onToggleFavorite: (assetId: string, e: React.MouseEvent) => void;
  onToggleFavoriteMulti?: (assetIds: string[], e: React.MouseEvent) => void;
  onDeleteAsset?: (asset: Asset) => void;
  onDeleteAssets?: (assets: Asset[]) => void;
  onOpenNativeAssets?: (assets: Asset[]) => void;
  onRegenerateThumbnails?: (assets: Asset[]) => void;
  onRegenerateTags?: (assets: Asset[]) => void;
  onCopyPaths?: (assets: Asset[]) => void;
  onOpenAISuggestions?: (assets: Asset[]) => void;
  viewMode: ViewMode;
  isRenaming?: boolean;
  onStartRename?: (assetId: string) => void;
  onCommitRename?: (assetId: string, newName: string) => void;
  onCancelRename?: () => void;
}

export const AssetCard = memo<AssetCardProps>(({
  asset,
  isSelected,
  selectedCount = 0,
  selectedAssets = [],
  onSelect,
  onContextMenuSelect,
  onDoubleClick,
  onToggleFavorite,
  onToggleFavoriteMulti,
  onDeleteAsset,
  onDeleteAssets,
  onOpenNativeAssets,
  onRegenerateThumbnails,
  onRegenerateTags,
  onCopyPaths,
  onOpenAISuggestions,
  viewMode,
  isRenaming = false,
  onStartRename,
  onCommitRename,
  onCancelRename
}) => {
  const [imgError, setImgError] = useState(false);
  const [contextMenu, setContextMenu] = useState<{ x: number; y: number } | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  const formatSize = (bytes: number) => {
    if (!bytes || bytes === 0) return '—';
    const k = 1024;
    const sizes = ['B', 'KB', 'MB', 'GB'];
    const i = Math.floor(Math.log(bytes) / Math.log(k));
    return parseFloat((bytes / Math.pow(k, i)).toFixed(1)) + ' ' + sizes[i];
  };

  const getCategoryIcon = (category: string, size = 30) => {
    switch (category) {
      case '3d':
        return <Box size={size} className="cat-icon cat-3d" />;
      case 'image':
        return <ImageIcon size={size} className="cat-icon cat-image" />;
      case 'video':
        return <Film size={size} className="cat-icon cat-video" />;
      case 'audio':
        return <Music size={size} className="cat-icon cat-audio" />;
      case 'document':
        return <FileText size={size} className="cat-icon cat-document" />;
      case 'code':
        return <Code size={size} className="cat-icon cat-code" />;
      case 'font':
        return <Type size={size} className="cat-icon cat-font" />;
      case 'archive':
        return <Archive size={size} className="cat-icon cat-archive" />;
      default:
        return <FileQuestion size={size} className="cat-icon cat-other" />;
    }
  };

  const cleanExt = asset.extension.toUpperCase().replace('.', '') || 'FILE';
  const is3D = asset.category === '3d';
  const isImage = asset.category === 'image';
  const hasColorLabel = Boolean(asset.colorLabel && asset.colorLabel !== 'none');
  const colorLabelClass = hasColorLabel ? `label-${asset.colorLabel}` : '';
  const colorLabelTitle = hasColorLabel ? `${asset.colorLabel} color label` : undefined;

  const initialThumb = asset.thumbnailUrl;

  const [currentThumb, setCurrentThumb] = useState<string | undefined>(initialThumb);
  const [editName, setEditName] = useState(asset.name);
  const renameInputRef = useRef<HTMLInputElement>(null);
  const thumbRetryRef = useRef(false);

  useEffect(() => {
    thumbRetryRef.current = false;
  }, [asset.id]);

  // Sync rename input when asset changes
  useEffect(() => {
    setEditName(asset.name);
  }, [asset.name]);

  // Quality of life: highlight full filename excluding extension when entering rename mode
  useEffect(() => {
    if (isRenaming) {
      const timer = setTimeout(() => {
        if (renameInputRef.current) {
          renameInputRef.current.focus();
          const lastDot = asset.name.lastIndexOf('.');
          if (lastDot > 0) {
            renameInputRef.current.setSelectionRange(0, lastDot);
          } else {
            renameInputRef.current.select();
          }
        }
      }, 30);
      return () => clearTimeout(timer);
    }
  }, [isRenaming, asset.name]);

  // Watch for thumbnail status/url updates on the asset prop
  useEffect(() => {
    if (asset.thumbnailUrl && asset.thumbnailUrl !== currentThumb) {
      setCurrentThumb(asset.thumbnailUrl);
      setImgError(false);
    }
  }, [asset.thumbnailUrl, currentThumb]);

  // Custom event listener for instant local thumbnail invalidation/refresh
  useEffect(() => {
    const handleInvalidate = (e: Event) => {
      const customEvent = e as CustomEvent<{ assetId: string }>;
      if (customEvent.detail && customEvent.detail.assetId === asset.id) {
        setCurrentThumb(undefined);
        setImgError(false);
      }
    };
    window.addEventListener('asset-thumbnail-invalidated', handleInvalidate);
    return () => window.removeEventListener('asset-thumbnail-invalidated', handleInvalidate);
  }, [asset.id]);

  // Custom event listener for background-generated thumbnails becoming ready.
  // The queue mutates `asset.thumbnailUrl` in place (no React state update on the
  // asset itself), so this card must react to the event directly rather than
  // waiting for a prop change that may never trigger a re-render on its own.
  useEffect(() => {
    const handleCaptured = (e: Event) => {
      const customEvent = e as CustomEvent<{ assetId: string; dataUrl: string }>;
      if (customEvent.detail && customEvent.detail.assetId === asset.id) {
        setCurrentThumb(customEvent.detail.dataUrl);
        setImgError(false);
      }
    };
    window.addEventListener('asset-thumbnail-captured', handleCaptured);
    return () => window.removeEventListener('asset-thumbnail-captured', handleCaptured);
  }, [asset.id]);

  // Lazy enqueue thumbnail generation for 3D/Video/Image/Audio assets when not yet generated
  useEffect(() => {
    if (!currentThumb && (is3D || asset.category === 'video' || isImage || asset.category === 'audio') && !imgError) {
      thumbnailQueue.enqueue(asset);
    }
  }, [asset.id, is3D, asset.category, isImage, currentThumb, imgError]);

  // Close context menu on outside click or scroll or Esc
  useEffect(() => {
    if (!contextMenu) return;

    const handleClickOutside = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setContextMenu(null);
      }
    };

    const handleScrollOrKey = () => setContextMenu(null);

    window.addEventListener('mousedown', handleClickOutside);
    window.addEventListener('scroll', handleScrollOrKey, true);
    window.addEventListener('keydown', handleScrollOrKey);
    return () => {
      window.removeEventListener('mousedown', handleClickOutside);
      window.removeEventListener('scroll', handleScrollOrKey, true);
      window.removeEventListener('keydown', handleScrollOrKey);
    };
  }, [contextMenu]);

  const handleRenameSubmit = () => {
    if (!isRenaming) return;
    const trimmed = editName.trim();
    if (trimmed && trimmed !== asset.name) {
      onCommitRename?.(asset.id, trimmed);
    } else {
      setEditName(asset.name);
      onCancelRename?.();
    }
  };

  const handleRenameKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    e.stopPropagation();
    if (e.key === 'Enter') {
      e.preventDefault();
      handleRenameSubmit();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      setEditName(asset.name);
      onCancelRename?.();
    }
  };

  const isMulti = isSelected && selectedAssets && selectedAssets.length > 1;

  const handleContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    if (onContextMenuSelect) {
      onContextMenuSelect(asset);
    } else {
      onSelect(asset, e);
    }
    // Keep context menu within window boundaries accurately
    const menuWidth = 220;
    const menuHeight = (isSelected && selectedAssets && selectedAssets.length > 1) ? 270 : 310;
    const x = Math.max(10, Math.min(e.clientX, window.innerWidth - menuWidth - 10));
    const y = Math.max(10, Math.min(e.clientY, window.innerHeight - menuHeight - 10));
    setContextMenu({ x, y });
  };

  const handleNativeOpen = (e?: React.MouseEvent) => {
    e?.stopPropagation();
    setContextMenu(null);
    if (onDoubleClick) {
      onDoubleClick(asset);
    } else {
      const api = getAssetAPI();
      if (api?.openNative) {
        api.openNative(asset.path);
      } else if (api?.openExternal) {
        api.openExternal(asset.path);
      }
    }
  };

  const handleOpenWith = (e?: React.MouseEvent) => {
    e?.stopPropagation();
    setContextMenu(null);
    const api = getAssetAPI();
    if (api?.openWith) {
      api.openWith(asset.path);
    } else if (api?.openExternal) {
      api.openExternal(asset.path);
    }
  };

  const handleShowInExplorer = (e?: React.MouseEvent) => {
    e?.stopPropagation();
    setContextMenu(null);
    const api = getAssetAPI();
    if (api?.openInExplorer) {
      api.openInExplorer(asset.path);
    }
  };

  const handleCopyPath = (e?: React.MouseEvent) => {
    e?.stopPropagation();
    setContextMenu(null);
    navigator.clipboard.writeText(asset.path);
  };

  const handleDelete = (e?: React.MouseEvent) => {
    e?.stopPropagation();
    setContextMenu(null);
    if (onDeleteAsset) {
      onDeleteAsset(asset);
    } else {
      const confirmMsg = `Are you sure you want to move "${asset.name}" to the Recycle Bin?`;
      if (window.confirm(confirmMsg)) {
        const api = getAssetAPI();
        if (api?.deleteAsset) {
          api.deleteAsset(asset.id);
        }
      }
    }
  };

  // Only handles this card's own local UI feedback (closing the context menu,
  // clearing the currently-shown preview); the actual invalidate-and-regenerate
  // logic lives in one place, App.tsx's handleRegenerateThumbnails, shared with
  // the multi-select "Regenerate Thumbnails" action below.
  const handleRefreshThumbnail = (e?: React.MouseEvent) => {
    e?.stopPropagation();
    setContextMenu(null);
    setImgError(false);
    setCurrentThumb(undefined);
    onRegenerateThumbnails?.([asset]);
  };

  // Same shape as handleRefreshThumbnail above: local UI cleanup only, the actual
  // regenerate-and-replace logic lives in App.tsx's handleRegenerateTags (shared with
  // the multi-select "Regenerate Tags" action below) — falls back to calling the
  // service directly if this card is ever rendered without that prop wired up.
  const handleRegenerateTags = (e?: React.MouseEvent) => {
    e?.stopPropagation();
    setContextMenu(null);
    if (onRegenerateTags) {
      onRegenerateTags([asset]);
    } else {
      autoTagQueue.regenerateTags(asset);
    }
  };

  const handleDragStart = (e: React.DragEvent) => {
    const target = e.target as HTMLElement;
    if (target.closest('button') || target.closest('.asset-context-menu')) {
      e.preventDefault();
      return;
    }
    e.preventDefault();
    const api = getAssetAPI();
    if (api?.startDrag) {
      if (isMulti) {
        api.startDrag(selectedAssets.map(a => a.path));
      } else {
        api.startDrag(asset.path);
      }
    }
  };

  // Render context menu modal via React Portal to prevent CSS transform container misplacement
  const renderContextMenu = () => {
    if (!contextMenu) return null;

    if (isMulti) {
      const totalSelectedSize = selectedAssets.reduce((sum, a) => sum + (a.size || 0), 0);
      const allFavorited = selectedAssets.every(a => a.favorite);

      return createPortal(
        <div
          ref={menuRef}
          className="asset-context-menu"
          style={{
            position: 'fixed',
            top: `${contextMenu.y}px`,
            left: `${contextMenu.x}px`,
            zIndex: 99999
          }}
          onClick={(e) => e.stopPropagation()}
        >
          <div className="context-menu-header">
            <span className="context-filename truncate">
              {selectedAssets.length} items selected
            </span>
            <span className="context-badge">{formatSize(totalSelectedSize)}</span>
          </div>
          <div className="context-menu-divider" />

          {/* Multi Open */}
          <button
            className="context-menu-item primary"
            onClick={(e) => {
              e.stopPropagation();
              setContextMenu(null);
              if (onOpenNativeAssets) {
                onOpenNativeAssets(selectedAssets);
              } else {
                selectedAssets.forEach(a => {
                  const api = getAssetAPI();
                  if (api?.openNative) api.openNative(a.path);
                  else if (api?.openExternal) api.openExternal(a.path);
                });
              }
            }}
          >
            <span className="context-menu-icon"><ExternalLink size={14} /></span>
            <span className="context-menu-label">Open All ({selectedAssets.length})</span>
          </button>

          <button
            className="context-menu-item"
            onClick={(e) => {
              e.stopPropagation();
              setContextMenu(null);
              const api = getAssetAPI();
              if (api?.openInExplorer && selectedAssets.length > 0) {
                api.openInExplorer(selectedAssets[0].path);
              }
            }}
          >
            <span className="context-menu-icon"><FolderOpen size={14} /></span>
            <span className="context-menu-label">Show in File Explorer</span>
          </button>

          <div className="context-menu-divider" />

          {/* Multi AI Suggestion for 3D Files */}
          {(() => {
            const isAiEnabled = loadLocalAISettings().enabled;
            if (isAiEnabled && selectedAssets.length > 0) {
              return (
                <>
                  <button
                    className="context-menu-item"
                    onClick={(e) => {
                      e.stopPropagation();
                      setContextMenu(null);
                      onOpenAISuggestions?.(selectedAssets);
                    }}
                    style={{ color: '#c084fc' }}
                  >
                    <span className="context-menu-icon"><Sparkles size={14} className="text-purple-400" /></span>
                    <span className="context-menu-label">Suggest File Names (AI) ({selectedAssets.length})</span>
                  </button>
                  <div className="context-menu-divider" />
                </>
              );
            }
            return null;
          })()}

          {/* Multi Favorites & Thumbnails */}
          <button
            className="context-menu-item"
            onClick={(e) => {
              e.stopPropagation();
              setContextMenu(null);
              if (onToggleFavoriteMulti) {
                onToggleFavoriteMulti(selectedAssets.map(a => a.id), e);
              } else {
                selectedAssets.forEach(a => onToggleFavorite(a.id, e));
              }
            }}
          >
            <span className="context-menu-icon">
              <Heart
                size={14}
                fill={allFavorited ? 'currentColor' : 'none'}
                className={allFavorited ? 'text-rose-400' : ''}
              />
            </span>
            <span className="context-menu-label">
              {allFavorited ? `Remove from Favorites (${selectedAssets.length})` : `Mark as Favorite (${selectedAssets.length})`}
            </span>
          </button>

          <button
            className="context-menu-item"
            onClick={async (e) => {
              e.stopPropagation();
              setContextMenu(null);
              if (onRegenerateThumbnails) {
                onRegenerateThumbnails(selectedAssets);
              } else {
                for (const item of selectedAssets) {
                  const api = getAssetAPI();
                  if (api?.invalidateThumbnail) await api.invalidateThumbnail(item.id);
                  item.thumbnailUrl = undefined;
                  item.thumbnailStatus = 'pending';
                  thumbnailQueue.invalidate(item.id);
                  if (item.category === '3d' || item.category === 'video' || item.category === 'image' || item.category === 'audio') {
                    thumbnailQueue.enqueue(item, true);
                  }
                }
              }
            }}
          >
            <span className="context-menu-icon"><RefreshCw size={14} /></span>
            <span className="context-menu-label">Regenerate Thumbnails ({selectedAssets.length})</span>
          </button>

          {(() => {
            const taggable = selectedAssets.filter((a) => AUTO_TAG_SUPPORTED_CATEGORIES.has(a.category));
            if (!loadLocalAISettings().enabled || taggable.length === 0) return null;
            return (
              <button
                className="context-menu-item"
                onClick={(e) => {
                  e.stopPropagation();
                  setContextMenu(null);
                  if (onRegenerateTags) {
                    onRegenerateTags(taggable);
                  } else {
                    autoTagQueue.regenerateTagsBatch(taggable);
                  }
                }}
              >
                <span className="context-menu-icon"><Tag size={14} /></span>
                <span className="context-menu-label">Regenerate Tags ({taggable.length})</span>
              </button>
            );
          })()}

          <div className="context-menu-divider" />

          {/* Multi Copy Paths */}
          <button
            className="context-menu-item"
            onClick={(e) => {
              e.stopPropagation();
              setContextMenu(null);
              if (onCopyPaths) {
                onCopyPaths(selectedAssets);
              } else {
                const pathStr = selectedAssets
                  .map(a => (a.path.includes(' ') ? `"${a.path}"` : a.path))
                  .join(' ');
                navigator.clipboard.writeText(pathStr);
              }
            }}
          >
            <span className="context-menu-icon"><Copy size={14} /></span>
            <span className="context-menu-label">Copy All Paths ({selectedAssets.length})</span>
          </button>

          <div className="context-menu-divider" />

          {/* Multi Move to Recycle Bin */}
          <button
            className="context-menu-item danger"
            onClick={(e) => {
              e.stopPropagation();
              setContextMenu(null);
              if (onDeleteAssets) {
                onDeleteAssets(selectedAssets);
              } else {
                const confirmMsg = `Are you sure you want to move ${selectedAssets.length} items to the Recycle Bin?`;
                if (window.confirm(confirmMsg)) {
                  selectedAssets.forEach(a => {
                    const api = getAssetAPI();
                    if (api?.deleteAsset) api.deleteAsset(a.id);
                  });
                }
              }
            }}
          >
            <span className="context-menu-icon"><Trash2 size={14} /></span>
            <span className="context-menu-label">Move {selectedAssets.length} items to Recycle Bin</span>
            <span className="context-menu-shortcut">Del</span>
          </button>
        </div>,
        document.body
      );
    }

    return createPortal(
      <div
        ref={menuRef}
        className="asset-context-menu"
        style={{
          position: 'fixed',
          top: `${contextMenu.y}px`,
          left: `${contextMenu.x}px`,
          zIndex: 99999
        }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="context-menu-header">
          <span className="context-filename truncate" title={asset.name}>{asset.name}</span>
          <span className="context-badge">{cleanExt}</span>
        </div>
        <div className="context-menu-divider" />
        
        {/* Open Actions */}
        <button className="context-menu-item primary" onClick={handleNativeOpen}>
          <span className="context-menu-icon"><ExternalLink size={14} /></span>
          <span className="context-menu-label">Open (Default App)</span>
        </button>
        <button className="context-menu-item" onClick={handleOpenWith}>
          <span className="context-menu-icon"><Layers size={14} /></span>
          <span className="context-menu-label">Open with...</span>
        </button>
        <button className="context-menu-item" onClick={handleShowInExplorer}>
          <span className="context-menu-icon"><FolderOpen size={14} /></span>
          <span className="context-menu-label">Show in File Explorer</span>
        </button>
        
        <div className="context-menu-divider" />
        
        {/* File & Asset Operations */}
        {(() => {
          const isAiEnabled = loadLocalAISettings().enabled;
          if (isAiEnabled) {
            return (
              <button
                className="context-menu-item"
                onClick={(e) => {
                  e.stopPropagation();
                  setContextMenu(null);
                  onOpenAISuggestions?.([asset]);
                }}
                style={{ color: '#c084fc' }}
              >
                <span className="context-menu-icon"><Sparkles size={14} className="text-purple-400" /></span>
                <span className="context-menu-label">Suggest File Name (AI)</span>
              </button>
            );
          }
          return null;
        })()}

        <button
          className="context-menu-item"
          onClick={(e) => {
            e.stopPropagation();
            setContextMenu(null);
            onStartRename?.(asset.id);
          }}
        >
          <span className="context-menu-icon"><Edit2 size={14} /></span>
          <span className="context-menu-label">Rename</span>
          <span className="context-menu-shortcut">F2</span>
        </button>
        <button
          className="context-menu-item"
          onClick={(e) => {
            onToggleFavorite(asset.id, e);
            setContextMenu(null);
          }}
        >
          <span className="context-menu-icon">
            <Heart size={14} fill={asset.favorite ? 'currentColor' : 'none'} className={asset.favorite ? 'text-rose-400' : ''} />
          </span>
          <span className="context-menu-label">{asset.favorite ? 'Remove Favorite' : 'Mark as Favorite'}</span>
        </button>
        <button className="context-menu-item" onClick={handleRefreshThumbnail}>
          <span className="context-menu-icon"><RefreshCw size={14} /></span>
          <span className="context-menu-label">Regenerate Thumbnail</span>
        </button>
        {loadLocalAISettings().enabled && AUTO_TAG_SUPPORTED_CATEGORIES.has(asset.category) && (
          <button className="context-menu-item" onClick={handleRegenerateTags}>
            <span className="context-menu-icon"><Tag size={14} /></span>
            <span className="context-menu-label">Regenerate Tags</span>
          </button>
        )}

        <div className="context-menu-divider" />

        {/* Copy / Info */}
        <button className="context-menu-item" onClick={handleCopyPath}>
          <span className="context-menu-icon"><Copy size={14} /></span>
          <span className="context-menu-label">Copy Full Path</span>
        </button>

        <div className="context-menu-divider" />

        {/* Deletion to Recycle Bin */}
        <button className="context-menu-item danger" onClick={handleDelete}>
          <span className="context-menu-icon"><Trash2 size={14} /></span>
          <span className="context-menu-label">Move to Recycle Bin</span>
          <span className="context-menu-shortcut">Del</span>
        </button>
      </div>,
      document.body
    );
  };

  // 1. COMPACT LIST VIEW (No thumbnails, high density table row)
  if (viewMode === 'list-compact') {
    return (
      <>
        <div 
          className={`asset-table-row asset-table-row-compact ${isSelected ? 'selected' : ''}`}
          draggable={!isRenaming}
          onDragStart={handleDragStart}
          onClick={(e) => onSelect(asset, e)}
          onDoubleClick={handleNativeOpen}
          onContextMenu={handleContextMenu}
        >
          <div className="table-col col-name">
            <div className="col-icon-mini">
              {getCategoryIcon(asset.category, 14)}
            </div>
            {hasColorLabel && <span className={`table-color-label ${colorLabelClass}`} title={colorLabelTitle} />}
            {asset.rating > 0 && (
              <span className="table-rating-badge" title={`${asset.rating}-star rating`}>
                <Star size={11} fill="currentColor" />
                <span>{asset.rating}</span>
              </span>
            )}
            {isRenaming ? (
              <input
                ref={renameInputRef}
                type="text"
                className="asset-rename-input compact"
                value={editName}
                onChange={(e) => setEditName(e.target.value)}
                onKeyDown={handleRenameKeyDown}
                onBlur={handleRenameSubmit}
                onClick={(e) => e.stopPropagation()}
                onDoubleClick={(e) => e.stopPropagation()}
                onContextMenu={(e) => e.stopPropagation()}
                draggable={false}
              />
            ) : (
              <span className="col-filename" title={asset.name}>{asset.name}</span>
            )}
          </div>
          <div className="table-col col-format">
            <span className={`table-format-badge badge-${asset.category}`}>{cleanExt}</span>
          </div>
          <div className="table-col col-size">
            {formatSize(asset.size)}
          </div>
          <div className="table-col col-date">
            {new Date(asset.modifiedAt).toLocaleDateString()}
          </div>
          <div className="table-col col-action">
            <button
              className={`table-fav-btn ${asset.favorite ? 'active' : ''}`}
              onClick={(e) => onToggleFavorite(asset.id, e)}
              title="Favorite"
            >
              <Heart size={13} fill={asset.favorite ? 'currentColor' : 'none'} />
            </button>
          </div>
        </div>
        {renderContextMenu()}
      </>
    );
  }

  // 2. REGULAR LIST VIEW (With thumbnails, medium density table row)
  if (viewMode === 'list') {
    return (
      <>
        <div 
          className={`asset-table-row asset-table-row-detailed ${isSelected ? 'selected' : ''}`}
          draggable={!isRenaming}
          onDragStart={handleDragStart}
          onClick={(e) => onSelect(asset, e)}
          onDoubleClick={handleNativeOpen}
          onContextMenu={handleContextMenu}
        >
          <div className="table-col col-name">
            <div className="col-thumb-detailed">
              {currentThumb && !imgError ? (
                <img
                  src={toAssetUrl(currentThumb)}
                  alt={asset.name}
                  className="col-thumb-img"
                  loading="lazy"
                  decoding="async"
                  draggable={false}
                  onError={() => {
                setImgError(true);
                if (thumbRetryRef.current) return;
                thumbRetryRef.current = true;
                const api = getAssetAPI();
                api?.invalidateThumbnail?.(asset.id).catch(() => {});
                thumbnailQueue.invalidate(asset.id);
                asset.thumbnailUrl = undefined;
                asset.thumbnailStatus = 'pending';
                thumbnailQueue.enqueue(asset, true);
              }}
                />
              ) : (
                <div className="col-thumb-fallback">
                  {getCategoryIcon(asset.category, 18)}
                </div>
              )}
            </div>
            {hasColorLabel && <span className={`table-color-label ${colorLabelClass}`} title={colorLabelTitle} />}
            <div className="col-text-group">
              {isRenaming ? (
                <input
                  ref={renameInputRef}
                  type="text"
                  className="asset-rename-input"
                  value={editName}
                  onChange={(e) => setEditName(e.target.value)}
                  onKeyDown={handleRenameKeyDown}
                  onBlur={handleRenameSubmit}
                  onClick={(e) => e.stopPropagation()}
                  onDoubleClick={(e) => e.stopPropagation()}
                  onContextMenu={(e) => e.stopPropagation()}
                  draggable={false}
                />
              ) : (
                <span className="col-filename font-bold" title={asset.name}>{asset.name}</span>
              )}
              {asset.tags && asset.tags.length > 0 ? (
                <div className="col-tags-preview">
                  {asset.rating > 0 && (
                    <span className="table-rating-badge" title={`${asset.rating}-star rating`}>
                      <Star size={11} fill="currentColor" />
                      <span>{asset.rating}</span>
                    </span>
                  )}
                  {asset.tags.slice(0, 3).map((t) => (
                    <span key={t} className="col-tag-chip">#{t}</span>
                  ))}
                </div>
              ) : (
                <div className="col-secondary-line">
                  {asset.rating > 0 && (
                    <span className="table-rating-badge" title={`${asset.rating}-star rating`}>
                      <Star size={11} fill="currentColor" />
                      <span>{asset.rating}</span>
                    </span>
                  )}
                  <span className="col-dir-path" title={asset.dirPath}>{asset.dirPath}</span>
                </div>
              )}
            </div>
          </div>
          <div className="table-col col-format">
            <span className={`table-format-badge badge-${asset.category}`}>{cleanExt}</span>
          </div>
          <div className="table-col col-size">
            {formatSize(asset.size)}
          </div>
          <div className="table-col col-date">
            {new Date(asset.modifiedAt).toLocaleDateString()}
          </div>
          <div className="table-col col-action">
            <button
              className={`table-fav-btn ${asset.favorite ? 'active' : ''}`}
              onClick={(e) => onToggleFavorite(asset.id, e)}
              title="Favorite"
            >
              <Heart size={14} fill={asset.favorite ? 'currentColor' : 'none'} />
            </button>
          </div>
        </div>
        {renderContextMenu()}
      </>
    );
  }

  // 3. GRID VIEW (Thumbnail cards)
  return (
    <>
      <div
        className={`asset-card ${isSelected ? 'selected' : ''} ${hasColorLabel ? `has-color-label ${colorLabelClass}` : ''}`}
        draggable={!isRenaming}
        onDragStart={handleDragStart}
        onClick={(e) => onSelect(asset, e)}
        onDoubleClick={handleNativeOpen}
        onContextMenu={handleContextMenu}
      >
        {hasColorLabel && <span className="card-color-label" title={colorLabelTitle} />}
        {/* Thumbnail Viewport */}
        <div className="card-thumbnail-wrap">
          {currentThumb && !imgError ? (
            <img
              src={toAssetUrl(currentThumb)}
              alt={asset.name}
              className="card-thumbnail-img"
              loading="lazy"
              decoding="async"
              draggable={false}
              onError={() => {
                setImgError(true);
                if (thumbRetryRef.current) return;
                thumbRetryRef.current = true;
                const api = getAssetAPI();
                api?.invalidateThumbnail?.(asset.id).catch(() => {});
                thumbnailQueue.invalidate(asset.id);
                asset.thumbnailUrl = undefined;
                asset.thumbnailStatus = 'pending';
                thumbnailQueue.enqueue(asset, true);
              }}
            />
          ) : (
            <div className="card-thumbnail-fallback">
              {getCategoryIcon(asset.category, 32)}
            </div>
          )}

          {/* Format Badge */}
          <span className={`card-badge badge-${asset.category}`}>
            {cleanExt}
          </span>

          {/* Favorite Button */}
          <button
            className={`card-fav-btn ${asset.favorite ? 'active' : ''}`}
            onClick={(e) => onToggleFavorite(asset.id, e)}
            title="Favorite"
          >
            <Heart size={12} fill={asset.favorite ? 'currentColor' : 'none'} />
          </button>

          {asset.rating > 0 && (
            <div className="card-rating-badge" title={`${asset.rating}-star rating`}>
              <Star size={12} fill="currentColor" />
              <span>{asset.rating}</span>
            </div>
          )}

          {/* 3D Polycount, Image Res, or Video Duration HUD in card */}
          {is3D && asset.metadata?.model3D?.triangles ? (
            <div className="card-meta-hud">
              {asset.metadata.model3D.triangles > 1000
                ? `${Math.round(asset.metadata.model3D.triangles / 1000)}k polys`
                : `${asset.metadata.model3D.triangles} polys`}
            </div>
          ) : isImage && asset.metadata?.image?.width ? (
            <div className="card-meta-hud">
              {asset.metadata.image.width}×{asset.metadata.image.height}
            </div>
          ) : asset.category === 'video' && asset.metadata?.video?.duration ? (
            <div className="card-meta-hud">
              {Math.floor(asset.metadata.video.duration / 60)}:
              {Math.floor(asset.metadata.video.duration % 60).toString().padStart(2, '0')}
            </div>
          ) : null}
        </div>

        {/* Card Info Body */}
        <div className="card-body">
          {isRenaming ? (
            <input
              ref={renameInputRef}
              type="text"
              className="asset-rename-input grid"
              value={editName}
              onChange={(e) => setEditName(e.target.value)}
              onKeyDown={handleRenameKeyDown}
              onBlur={handleRenameSubmit}
              onClick={(e) => e.stopPropagation()}
              onDoubleClick={(e) => e.stopPropagation()}
              onContextMenu={(e) => e.stopPropagation()}
              draggable={false}
            />
          ) : (
            <span className="card-title" title={asset.name}>
              {asset.name}
            </span>
          )}
          <div className="card-details">
            <span>{formatSize(asset.size)}</span>
            <span>{new Date(asset.modifiedAt).toLocaleDateString()}</span>
          </div>
        </div>
      </div>
      {renderContextMenu()}
    </>
  );
});


