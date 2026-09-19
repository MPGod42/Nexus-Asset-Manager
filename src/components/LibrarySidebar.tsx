import React, { useState } from 'react';
import {
  FolderPlus,
  Folder,
  Box,
  Image as ImageIcon,
  Music,
  Film,
  FileText,
  Type,
  Archive,
  Code,
  Heart,
  Clock,
  Layers,
  Trash2,
  RefreshCw,
  HardDrive,
  AlertTriangle,
  CheckCircle2,
  Power,
  PowerOff
} from 'lucide-react';
import { LibraryFolder, AssetCategory, FilterState } from '../types/asset';
import { UnmountConfirmModal } from './UnmountConfirmModal';

interface LibrarySidebarProps {
  folders: LibraryFolder[];
  filterState: FilterState;
  onFilterChange: (updates: Partial<FilterState>) => void;
  onAddFolder: () => void;
  onRemoveFolder: (folderId: string) => void;
  onRescanFolder: (folderPath: string) => void;
  onResumeFolder?: (folderPath: string) => void;
  onRescanAll: () => void;
  onOpenDiscoveryJobs?: () => void;
  isIndexing: boolean;
  autoSyncEnabled: boolean;
  onToggleAutoSync: () => void;
  totalAssetsCount: number;
  categoryCounts: Record<AssetCategory, number>;
  width: number;
}

export const LibrarySidebar: React.FC<LibrarySidebarProps> = ({
  folders,
  filterState,
  onFilterChange,
  onAddFolder,
  onRemoveFolder,
  onRescanFolder,
  onResumeFolder,
  onRescanAll,
  onOpenDiscoveryJobs,
  isIndexing,
  autoSyncEnabled,
  onToggleAutoSync,
  totalAssetsCount,
  categoryCounts,
  width
}) => {
  const [folderToUnmount, setFolderToUnmount] = useState<LibraryFolder | null>(null);

  const categories: Array<{ id: AssetCategory; label: string; icon: React.ReactNode }> = [
    { id: '3d', label: '3D Models & Meshes', icon: <Box size={16} className="text-blue-400" /> },
    { id: 'image', label: 'Images & Textures', icon: <ImageIcon size={16} className="text-emerald-400" /> },
    { id: 'video', label: 'Video & Animation', icon: <Film size={16} className="text-rose-400" /> },
    { id: 'audio', label: 'Audio & SFX', icon: <Music size={16} className="text-amber-400" /> },
    { id: 'document', label: 'Documents & PDFs', icon: <FileText size={16} className="text-cyan-400" /> },
    { id: 'code', label: 'Scripts & Shaders', icon: <Code size={16} className="text-purple-400" /> },
    { id: 'font', label: 'Fonts & Typography', icon: <Type size={16} className="text-pink-400" /> },
    { id: 'archive', label: 'Archives & Packs', icon: <Archive size={16} className="text-orange-400" /> },
  ];

  const handleCategoryClick = (cat: AssetCategory) => {
    if (filterState.categories.includes(cat) && filterState.categories.length === 1) {
      // Toggle off to show all
      onFilterChange({ categories: [] });
    } else {
      onFilterChange({ categories: [cat] });
    }
  };

  return (
    <aside
      className="pane-sidebar"
      style={{
        width: `${width}px`,
        minWidth: `${width}px`,
        maxWidth: `${width}px`,
        flex: `0 0 ${width}px`
      }}
    >
      <div className="sidebar-header">
        <span className="sidebar-title">Asset Explorer</span>
        <button 
          className="sidebar-action-btn"
          onClick={onAddFolder}
          title="Add local folder to library"
        >
          <FolderPlus size={14} />
          <span>Add Folder</span>
        </button>
      </div>

      <div className="sidebar-scroll">
        {/* Quick Collections */}
        <div className="sidebar-section">
          <div className="sidebar-section-title">Library</div>

          <div
            className={`sidebar-item ${filterState.categories.length === 0 && !filterState.onlyFavorites && !filterState.folderId ? 'active' : ''}`}
            onClick={() => onFilterChange({ categories: [], onlyFavorites: false, folderId: undefined })}
          >
            <div className="sidebar-item-left">
              <Layers size={16} className="text-blue-400" />
              <span>All Assets</span>
            </div>
            <span className="sidebar-count">{totalAssetsCount}</span>
          </div>

          <div
            className={`sidebar-item ${filterState.onlyFavorites ? 'active' : ''}`}
            onClick={() => onFilterChange({ onlyFavorites: !filterState.onlyFavorites })}
          >
            <div className="sidebar-item-left">
              <Heart size={16} fill="currentColor" className="text-rose-400" />
              <span>Favorites</span>
            </div>
          </div>
        </div>

        {/* Categories Section */}
        <div className="sidebar-section">
          <div className="sidebar-section-title">Categories</div>

          {categories.map((cat) => {
            const count = categoryCounts[cat.id] || 0;
            const isActive = filterState.categories.includes(cat.id);

            return (
              <div
                key={cat.id}
                className={`sidebar-item ${isActive ? 'active' : ''}`}
                onClick={() => handleCategoryClick(cat.id)}
              >
                <div className="sidebar-item-left">
                  {cat.icon}
                  <span>{cat.label}</span>
                </div>
                <span className="sidebar-count">{count}</span>
              </div>
            );
          })}
        </div>

        {/* Connected Folders / Storage Locations */}
        <div className="sidebar-section">
          <div className="sidebar-section-title">
            <span>Mounted Folders</span>
            <div className="sidebar-section-title-actions">
              <span className="sidebar-count">{folders.length}</span>
              <button
                className={`sidebar-item-btn ${!autoSyncEnabled ? 'btn-active' : ''}`}
                onClick={onToggleAutoSync}
                title={
                  autoSyncEnabled
                    ? 'Turn off automatic library sync. Watching and automatic reconciliation stop; manual rescans continue.'
                    : 'Automatic library sync is off. Click to resume watching and reconciliation.'
                }
              >
                {autoSyncEnabled ? <Power size={12} /> : <PowerOff size={12} />}
              </button>
              <button
                className={`sidebar-item-btn ${isIndexing ? 'btn-active' : ''}`}
                onClick={onRescanAll}
                disabled={isIndexing}
                title={isIndexing ? 'Scanning & synchronizing library...' : 'Rescan & sync all mounted folders'}
              >
                <RefreshCw size={12} className={isIndexing ? 'spin-anim text-blue-400' : ''} />
              </button>
            </div>
          </div>

          {folders.length === 0 ? (
            <div className="sidebar-empty-folders">
              <div className="sidebar-empty-folders-icon-wrap">
                <HardDrive size={20} />
              </div>
              <span className="sidebar-empty-folders-title">No Folders Mounted</span>
              <span className="sidebar-empty-folders-desc">
                Mount local folders to scan 3D models and media.
              </span>
              <button className="sidebar-empty-mount-btn" onClick={onAddFolder}>
                <FolderPlus size={13} />
                <span>Mount Folder</span>
              </button>
            </div>
          ) : (
            folders.map((folder) => {
              const isSelected = filterState.folderId === folder.id;
              const isScanning = folder.status === 'scanning';
              const isInterrupted = folder.status === 'interrupted';

              return (
                <div
                  key={folder.id}
                  className={`sidebar-item ${isSelected ? 'active' : ''} ${isInterrupted ? 'item-interrupted' : ''}`}
                  onClick={() => onFilterChange({ folderId: isSelected ? undefined : folder.id })}
                >
                  <div className="sidebar-item-left min-w-0" title={`${folder.name}\n${folder.path}`}>
                    <Folder size={15} className={`flex-shrink-0 ${isScanning ? 'text-blue-400' : isInterrupted ? 'text-amber-400' : 'text-yellow-400'}`} />
                    <span className="truncate">{folder.name}</span>
                  </div>

                  <div className="sidebar-item-actions flex items-center gap-1">
                    {isInterrupted ? (
                      <button
                        className="sidebar-scan-badge interrupted"
                        onClick={(e) => {
                          e.stopPropagation();
                          if (onResumeFolder) {
                            onResumeFolder(folder.path);
                          } else {
                            onRescanFolder(folder.path);
                          }
                        }}
                        title="Scan was interrupted. Click to resume from where you left off."
                      >
                        <AlertTriangle size={10} />
                        <span>Resume</span>
                      </button>
                    ) : isScanning ? (
                      <button
                        type="button"
                        className="sidebar-scan-badge scanning"
                        onClick={(e) => {
                          e.stopPropagation();
                          onOpenDiscoveryJobs?.();
                        }}
                        title={`Scanning: ${folder.scannedDirs || 0}/${folder.totalDirs || 0} directories. Click to view background jobs.`}
                      >
                        {folder.scanProgress && folder.scanProgress > 0 ? `${folder.scanProgress}%` : 'Scanning'}
                      </button>
                    ) : folder.assetCount > 0 ? (
                      <span className="sidebar-count">{folder.assetCount}</span>
                    ) : null}

                    <button
                      className={`sidebar-item-btn ${isScanning ? 'btn-active' : ''}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (!isScanning) {
                          onRescanFolder(folder.path);
                        }
                      }}
                      disabled={isScanning}
                      title={isScanning ? 'Scanning in progress...' : 'Rescan folder'}
                    >
                      <RefreshCw size={12} className={isScanning ? 'spin-anim text-blue-400' : ''} />
                    </button>
                    <button
                      className="sidebar-item-btn btn-danger"
                      onClick={(e) => {
                        e.stopPropagation();
                        setFolderToUnmount(folder);
                      }}
                      title="Unmount folder"
                    >
                      <Trash2 size={12} />
                    </button>
                  </div>
                </div>
              );
            })
          )}
        </div>
      </div>

      {/* Unmount Folder Confirmation Warning Dialog */}
      <UnmountConfirmModal
        folder={folderToUnmount}
        isOpen={Boolean(folderToUnmount)}
        onClose={() => setFolderToUnmount(null)}
        onConfirm={() => {
          if (folderToUnmount) {
            onRemoveFolder(folderToUnmount.id);
            setFolderToUnmount(null);
          }
        }}
      />
    </aside>
  );
};
