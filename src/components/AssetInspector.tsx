import React, { useState, useEffect } from 'react';
import { getAssetAPI } from '../lib/assetApi';
import { Asset, AssetMetadata } from '../types/asset';
import { pluginRegistry } from '../plugins/registry';
import { 
  Eye, 
  Info, 
  ExternalLink, 
  FolderOpen, 
  Copy, 
  Check, 
  Star, 
  X, 
  Plus, 
  Layers, 
  GripVertical,
  Edit2,
  Sparkles
} from 'lucide-react';

interface AssetInspectorProps {
  asset: Asset | null;
  onClose?: () => void;
  onUpdateAsset?: (assetId: string, updates: Partial<Asset>) => void;
  // Shared with the asset grid's inline rename (via App.tsx) so only one rename
  // UI can ever be active for a given asset at a time.
  renamingAssetId?: string | null;
  onStartRename?: (assetId: string) => void;
  onCommitRename?: (assetId: string, newName: string) => void;
  onCancelRename?: () => void;
  onOpenAISuggestions?: (assets: Asset[]) => void;
  width: number;
}

export const AssetInspector: React.FC<AssetInspectorProps> = ({
  asset,
  onClose,
  onUpdateAsset,
  renamingAssetId,
  onStartRename,
  onCommitRename,
  onCancelRename,
  onOpenAISuggestions,
  width
}) => {
  const [activeTab, setActiveTab] = useState<'preview' | 'details'>('preview');
  const [copiedPath, setCopiedPath] = useState(false);
  const [newTagInput, setNewTagInput] = useState('');
  const isRenaming = Boolean(asset) && renamingAssetId === asset?.id;
  const [renameValue, setRenameValue] = useState(asset?.name || '');
  const renameInputRef = React.useRef<HTMLInputElement>(null);

  // Reset the edit buffer whenever the selected asset changes
  useEffect(() => {
    if (asset) {
      setRenameValue(asset.name);
    }
  }, [asset?.id, asset?.name]);

  // Quality of life: highlight full filename excluding extension when entering rename mode
  useEffect(() => {
    if (isRenaming && asset) {
      setRenameValue(asset.name);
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
      }, 20);
      return () => clearTimeout(timer);
    }
  }, [isRenaming, asset?.name]);

  const handleCommitInspectorRename = () => {
    if (!isRenaming || !asset) return;
    const trimmed = renameValue.trim();
    if (trimmed && trimmed !== asset.name) {
      onCommitRename?.(asset.id, trimmed);
    } else {
      setRenameValue(asset.name);
      onCancelRename?.();
    }
  };

  // Fetch actual file size and modified timestamp on-demand when selected
  useEffect(() => {
    if (!asset || asset.size > 0) return;
    const api = getAssetAPI();
    if (api?.getFileStats) {
      api.getFileStats(asset.path).then((stats: any) => {
        if (stats && onUpdateAsset) {
          onUpdateAsset(asset.id, {
            size: stats.size,
            modifiedAt: stats.modifiedAt,
            createdAt: stats.createdAt
          });
        }
      });
    }
  }, [asset?.id, asset?.path, asset?.size]);

  if (!asset) {
    return (
      <aside
        className="pane-inspector"
        style={{
          width: `${width}px`,
          minWidth: `${width}px`,
          maxWidth: `${width}px`,
          flex: `0 0 ${width}px`
        }}
      >
        <div className="inspector-empty-state">
          <div className="inspector-empty-icon-wrap">
            <Info size={24} />
          </div>
          <h4 className="inspector-empty-title">No Asset Selected</h4>
          <p className="inspector-empty-desc">
            Select any 3D model, image, or document from the explorer to preview geometry and inspect metadata.
          </p>
        </div>
      </aside>
    );
  }

  const plugin = pluginRegistry.getPluginForExtension(asset.extension);
  const PreviewComp = plugin.PreviewComponent;

  const formatSize = (bytes: number) => {
    if (bytes === 0) return '0 B';
    const k = 1024;
    const sizes = ['B', 'KB', 'MB', 'GB'];
    const i = Math.floor(Math.log(bytes) / Math.log(k));
    return parseFloat((bytes / Math.pow(k, i)).toFixed(2)) + ' ' + sizes[i];
  };

  const handleCopyPath = () => {
    navigator.clipboard.writeText(asset.path);
    setCopiedPath(true);
    setTimeout(() => setCopiedPath(false), 2000);
  };

  const handleOpenInExplorer = () => {
    getAssetAPI()?.openInExplorer(asset.path);
  };

  const handleOpenExternal = () => {
    const api = getAssetAPI();
    if (api?.openNative) {
      api.openNative(asset.path);
    } else if (api?.openExternal) {
      api.openExternal(asset.path);
    }
  };

  const handleOpenWith = () => {
    const api = getAssetAPI();
    if (api?.openWith) {
      api.openWith(asset.path);
    } else if (api?.openExternal) {
      api.openExternal(asset.path);
    }
  };

  const handleRatingChange = (rating: number) => {
    onUpdateAsset?.(asset.id, { rating });
  };

  const handleColorLabelChange = (colorLabel: any) => {
    onUpdateAsset?.(asset.id, { colorLabel });
  };

  const handleAddTag = (e: React.KeyboardEvent) => {
    if (e.key === 'Enter' && newTagInput.trim()) {
      const tag = newTagInput.trim().toLowerCase();
      if (!asset.tags.includes(tag)) {
        onUpdateAsset?.(asset.id, { tags: [...asset.tags, tag] });
      }
      setNewTagInput('');
    }
  };

  const handleRemoveTag = (tagToRemove: string) => {
    onUpdateAsset?.(asset.id, {
      tags: asset.tags.filter((t) => t !== tagToRemove)
    });
  };

  const handleUpdateMetadata = (updates: Partial<AssetMetadata>) => {
    onUpdateAsset?.(asset.id, {
      metadata: {
        ...(asset.metadata || {}),
        ...updates
      }
    });
  };

  return (
    <aside
      className="pane-inspector"
      style={{
        width: `${width}px`,
        minWidth: `${width}px`,
        maxWidth: `${width}px`,
        flex: `0 0 ${width}px`
      }}
    >
      {/* Preview is isolated; file details and organization controls belong together. */}
      <div className="inspector-tabs">
        <button
          type="button"
          className={`inspector-tab ${activeTab === 'preview' ? 'active' : ''}`}
          onClick={() => setActiveTab('preview')}
        >
          <span className="flex items-center justify-center gap-1.5">
            <Eye size={14} /> Preview
          </span>
        </button>
        <button
          type="button"
          className={`inspector-tab ${activeTab === 'details' ? 'active' : ''}`}
          onClick={() => setActiveTab('details')}
        >
          <span className="flex items-center justify-center gap-1.5">
            <Info size={14} /> Details &amp; organize
          </span>
        </button>
      </div>

      {/* Tab Contents */}
      <div className="inspector-body">
        {activeTab === 'preview' && (
          <PreviewComp
            asset={asset}
            onUpdateMetadata={handleUpdateMetadata}
          />
        )}

        {activeTab === 'details' && (
          <div className="inspector-details">
            <section className="inspector-asset-header">
              <div className="inspector-file-mark">
                <span>{asset.extension.replace('.', '').slice(0, 4) || 'FILE'}</span>
              </div>
              <div className="inspector-file-heading">
                <span className="inspector-kicker">Selected asset</span>
                {isRenaming ? (
                  <input
                    ref={renameInputRef}
                    type="text"
                    className="inspector-rename-input"
                    value={renameValue}
                    onChange={(e) => setRenameValue(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') {
                        e.preventDefault();
                        handleCommitInspectorRename();
                      } else if (e.key === 'Escape') {
                        e.preventDefault();
                        setRenameValue(asset.name);
                        onCancelRename?.();
                      }
                    }}
                  />
                ) : (
                  <div className="inspector-name-row">
                    <h2 className="inspector-file-name" title={asset.name}>{asset.name}</h2>
                    <button type="button" className="inspector-icon-action" title="Rename file (F2)" onClick={() => onStartRename?.(asset.id)}>
                      <Edit2 size={13} />
                    </button>
                    {onOpenAISuggestions && (
                      <button type="button" className="inspector-icon-action is-ai" title="Suggest file name with AI" onClick={() => onOpenAISuggestions([asset])}>
                        <Sparkles size={13} />
                      </button>
                    )}
                  </div>
                )}
                <span className="inspector-file-subtitle">{asset.category} · {formatSize(asset.size)}</span>
              </div>
            </section>

            <section className="inspector-action-group" aria-label="File actions">
              <button type="button" className="inspector-open-btn" onClick={handleOpenExternal} title="Open with the default application">
                <ExternalLink size={15} />
                <span>Open file</span>
              </button>
              <button type="button" className="inspector-action-btn" onClick={handleOpenWith} title="Open with a specific program">
                <Layers size={14} />
                <span>Open with</span>
              </button>
              <button type="button" className="inspector-action-btn" onClick={handleOpenInExplorer} title="Reveal in Windows File Explorer">
                <FolderOpen size={14} />
                <span>Reveal</span>
              </button>
              <div
                className="inspector-drag-target"
                draggable={true}
                onDragStart={(e) => {
                  e.preventDefault();
                  const api = getAssetAPI();
                  if (api?.startDrag) api.startDrag(asset.path);
                }}
                title="Drag this asset into another compatible app"
              >
                <GripVertical size={15} />
                <span>Drag into another app</span>
              </div>
            </section>

            <section>
              <div className="details-section-heading">
                <div className="details-section-title">File information</div>
                <span className="details-section-hint">Basics</span>
              </div>
              <div className="details-table">
                <div className="details-row">
                  <span className="details-label">Format</span>
                  <span className="details-val font-mono">{asset.extension.toUpperCase().replace('.', '')}</span>
                </div>
                <div className="details-row">
                  <span className="details-label">Size</span>
                  <span className="details-val mono">{formatSize(asset.size)}</span>
                </div>
                <div className="details-row">
                  <span className="details-label">Date Modified</span>
                  <span className="details-val">{new Date(asset.modifiedAt).toLocaleString()}</span>
                </div>
                <div className="details-row">
                  <span className="details-label">Date Created</span>
                  <span className="details-val">{new Date(asset.createdAt).toLocaleString()}</span>
                </div>
              </div>
            </section>

            {/* Format Specific Metadata if present */}
            {asset.metadata?.model3D && (
              <div>
                <div className="details-section-title">3D Mesh Geometry</div>
                <div className="details-table">
                  <div className="details-row">
                    <span className="details-label">Triangles</span>
                    <span className="details-val mono">{asset.metadata.model3D.triangles?.toLocaleString() || 0}</span>
                  </div>
                  <div className="details-row">
                    <span className="details-label">Vertices</span>
                    <span className="details-val mono">{asset.metadata.model3D.vertices?.toLocaleString() || 0}</span>
                  </div>
                  <div className="details-row">
                    <span className="details-label">Meshes</span>
                    <span className="details-val mono">{asset.metadata.model3D.meshCount || 1}</span>
                  </div>
                  <div className="details-row">
                    <span className="details-label">Materials</span>
                    <span className="details-val mono">{asset.metadata.model3D.materialCount || 1}</span>
                  </div>
                  {asset.metadata.model3D.bounds && (
                    <div className="details-row">
                      <span className="details-label">Dimensions (XYZ)</span>
                      <span className="details-val mono">
                        {asset.metadata.model3D.bounds.width} × {asset.metadata.model3D.bounds.height} × {asset.metadata.model3D.bounds.depth}
                      </span>
                    </div>
                  )}
                </div>
              </div>
            )}

            {asset.metadata?.image && (
              <div>
                <div className="details-section-title">Image Properties</div>
                <div className="details-table">
                  <div className="details-row">
                    <span className="details-label">Dimensions</span>
                    <span className="details-val mono">{asset.metadata.image.width} × {asset.metadata.image.height} px</span>
                  </div>
                  <div className="details-row">
                    <span className="details-label">Megapixels</span>
                    <span className="details-val mono">{asset.metadata.image.megapixels} MP</span>
                  </div>
                  <div className="details-row">
                    <span className="details-label">Aspect Ratio</span>
                    <span className="details-val mono">{asset.metadata.image.aspectRatio} : 1</span>
                  </div>
                </div>
              </div>
            )}

            <section>
              <div className="details-section-heading">
                <div className="details-section-title">Location</div>
                <button type="button" className="inspector-copy-path" onClick={handleCopyPath} title="Copy full path">
                  {copiedPath ? <Check size={13} /> : <Copy size={13} />}
                  {copiedPath ? 'Copied' : 'Copy path'}
                </button>
              </div>
              <div className="path-box">
                <span className="truncate">{asset.path}</span>
              </div>
            </section>
            <section className="inspector-organize-card">
              <div className="details-section-heading">
                <div className="details-section-title">Organize</div>
                <span className="details-section-hint">Personalize</span>
              </div>
              <div className="organize-control-row">
                <span className="organize-control-label">Rating</span>
                <div className="rating-stars">
                {[1, 2, 3, 4, 5].map((star) => (
                  <button
                    type="button"
                    key={star}
                    className={`star-btn ${star <= asset.rating ? 'filled' : ''}`}
                    onClick={() => handleRatingChange(star === asset.rating ? 0 : star)}
                    aria-label={`${star} star${star === 1 ? '' : 's'}`}
                  >
                    <Star size={17} fill={star <= asset.rating ? 'currentColor' : 'none'} />
                  </button>
                ))}
                </div>
              </div>

              <div className="organize-control-row">
                <span className="organize-control-label">Label</span>
                <div className="color-labels-row">
                {[
                  { id: 'none', color: '#334155' },
                  { id: 'red', color: '#ef4444' },
                  { id: 'orange', color: '#f97316' },
                  { id: 'yellow', color: '#f59e0b' },
                  { id: 'green', color: '#10b981' },
                  { id: 'blue', color: '#3b82f6' },
                  { id: 'purple', color: '#8b5cf6' }
                ].map((c) => (
                  <button
                    type="button"
                    key={c.id}
                    className={`color-dot-btn ${asset.colorLabel === c.id ? 'active' : ''}`}
                    style={{ backgroundColor: c.color }}
                    onClick={() => handleColorLabelChange(c.id)}
                    title={`${c.id} label`}
                    aria-label={`${c.id} label`}
                  />
                ))}
                </div>
              </div>

              <div className="organize-tags">
                <span className="organize-control-label">Tags</span>
                <div className="tags-wrap">
                {asset.tags.map((tag) => (
                  <div key={tag} className="tag-badge">
                    <span>{tag}</span>
                    <X
                      size={12}
                      className="tag-remove-btn"
                      onClick={() => handleRemoveTag(tag)}
                    />
                  </div>
                ))}
                <input
                  type="text"
                  placeholder="+ Add tag..."
                  value={newTagInput}
                  onChange={(e) => setNewTagInput(e.target.value)}
                  onKeyDown={handleAddTag}
                  className="tag-add-input"
                />
                </div>
              </div>
            </section>
          </div>
        )}
      </div>
    </aside>
  );
};
