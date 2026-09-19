import React, { useEffect, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { getAssetAPI } from '../lib/assetApi';
import { 
  Search, 
  X, 
  Box,
  Layers,
  Terminal,
  Settings,
  Minus,
  Square,
  Copy
} from 'lucide-react';
import { FilterState, AssetCategory } from '../types/asset';

interface UnifiedHeaderProps {
  filterState: FilterState;
  onFilterChange: (updates: Partial<FilterState>) => void;
  onOpenSettings?: () => void;
  totalAssetsCount: number;
  filteredCount: number;
  activeFolderName?: string;
}

export const UnifiedHeader: React.FC<UnifiedHeaderProps> = ({
  filterState,
  onFilterChange,
  onOpenSettings,
  totalAssetsCount,
  filteredCount,
  activeFolderName
}) => {
  const [isMaximized, setIsMaximized] = useState(false);
  const [searchInput, setSearchInput] = useState(filterState.searchQuery);

  useEffect(() => {
    setSearchInput(filterState.searchQuery);
  }, [filterState.searchQuery]);

  useEffect(() => {
    if (searchInput === filterState.searchQuery) return;
    const handle = window.setTimeout(() => {
      onFilterChange({ searchQuery: searchInput });
    }, 150);
    return () => window.clearTimeout(handle);
  }, [searchInput, filterState.searchQuery, onFilterChange]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    try {
      const win = getCurrentWindow();
      win.isMaximized().then(setIsMaximized).catch(() => {});
      win.onResized(() => {
        win.isMaximized().then(setIsMaximized).catch(() => {});
      }).then((fn) => {
        unlisten = fn;
      }).catch(() => {});
    } catch {
      // browser preview
    }
    return () => {
      unlisten?.();
    };
  }, []);

  const categories: Array<{ id: AssetCategory; label: string }> = [
    { id: '3d', label: '3D Models' },
    { id: 'image', label: 'Images' },
    { id: 'video', label: 'Videos' },
    { id: 'audio', label: 'Audio' },
    { id: 'document', label: 'Documents' },
    { id: 'code', label: 'Code' },
    { id: 'font', label: 'Fonts' },
    { id: 'archive', label: 'Archives' },
  ];

  return (
    <header className="unified-header" data-tauri-drag-region>
      {/* Left: Brand + Breadcrumb / Location Badge */}
      <div className="header-left">
        <div className="brand-section">
          <div className="brand-logo">
            <Box size={16} />
          </div>
          <span className="brand-name">Nexus</span>
        </div>

        <div className="header-location-pill" title={activeFolderName || 'All Library Assets'}>
          <Layers size={13} className="text-blue-400" />
          <span className="location-name truncate">
            {activeFolderName ? activeFolderName : filterState.categories.length === 1 ? filterState.categories[0].toUpperCase() : 'All Assets'}
          </span>
          <span className="location-count">
            {filteredCount === totalAssetsCount ? totalAssetsCount.toLocaleString() : `${filteredCount.toLocaleString()}/${totalAssetsCount.toLocaleString()}`}
          </span>
        </div>
      </div>

      {/* Center: Integrated Search with Filter Dropdown */}
      <div className="header-center">
        <div className="search-box">
          <Search size={14} className="text-slate-400" />
          <input
            type="text"
            placeholder="Quick search (e.g. .glb, character, texture)..."
            value={searchInput}
            onChange={(e) => setSearchInput(e.target.value)}
            className="search-input"
          />
          {searchInput && (
            <button 
              className="text-slate-400 hover:text-white"
              onClick={() => {
                setSearchInput('');
                onFilterChange({ searchQuery: '' });
              }}
            >
              <X size={13} />
            </button>
          )}

          {/* Quick Category Filter Selector in Search */}
          <select
            className="search-category-select"
            value={filterState.categories.length === 1 ? filterState.categories[0] : ''}
            onChange={(e) => {
              const val = e.target.value as AssetCategory;
              onFilterChange({ categories: val ? [val] : [] });
            }}
          >
            <option value="">All Formats</option>
            {categories.map((c) => (
              <option key={c.id} value={c.id}>{c.label}</option>
            ))}
          </select>
        </div>
      </div>

      {/* Right: Controls & Actions */}
      <div className="header-right">
        {/* DevTools Toggle Button */}
        <button
          className="header-icon-btn devtools-toggle-btn"
          onClick={() => {
            const api = getAssetAPI();
            if (api?.toggleDevTools) {
              api.toggleDevTools();
            }
          }}
          title="Open / Toggle Developer Tools (F12)"
        >
          <Terminal size={14} />
        </button>

        {/* Settings Menu Button */}
        <button
          className="header-icon-btn settings-toggle-btn"
          onClick={onOpenSettings}
          title="Settings & Preferences"
        >
          <Settings size={14} />
        </button>

        <div className="window-controls">
          <button
            className="window-control-btn"
            title="Minimize"
            onClick={() => getCurrentWindow().minimize().catch(() => {})}
          >
            <Minus size={12} />
          </button>
          <button
            className="window-control-btn"
            title={isMaximized ? 'Restore' : 'Maximize'}
            onClick={() => getCurrentWindow().toggleMaximize().catch(() => {})}
          >
            {isMaximized ? <Copy size={11} /> : <Square size={11} />}
          </button>
          <button
            className="window-control-btn window-control-close"
            title="Close"
            onClick={() => getCurrentWindow().close().catch(() => {})}
          >
            <X size={13} />
          </button>
        </div>
      </div>
    </header>
  );
};

