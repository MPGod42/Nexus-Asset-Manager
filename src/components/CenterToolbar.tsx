import React from 'react';
import {
  LayoutGrid,
  List,
  AlignJustify,
  ArrowUp,
  ArrowDown,
  FolderPlus
} from 'lucide-react';
import { ViewMode, SortField, SortOrder } from '../types/asset';

export interface CenterToolbarProps {
  viewMode: ViewMode;
  onViewModeChange: (mode: ViewMode) => void;
  sortField: SortField;
  onSortFieldChange: (field: SortField) => void;
  sortOrder: SortOrder;
  onSortOrderChange: (order: SortOrder) => void;
  cardSize: number;
  onCardSizeChange: (size: number) => void;
  onAddFolder: () => void;
}

export const CenterToolbar: React.FC<CenterToolbarProps> = ({
  viewMode,
  onViewModeChange,
  sortField,
  onSortFieldChange,
  sortOrder,
  onSortOrderChange,
  cardSize,
  onCardSizeChange,
  onAddFolder
}) => {
  return (
    <div className="center-toolbar">
      {/* Left: Actions (Mount Folder — rescan/sync now lives in the sidebar next to
          Mounted Folders, alongside the per-folder rescan buttons) */}
      <div className="center-toolbar-left">
        <button
          className="header-primary-action-btn"
          onClick={onAddFolder}
          title="Mount folder from filesystem"
        >
          <FolderPlus size={14} />
          <span>Mount Folder</span>
        </button>
      </div>

      {/* Right: Display & Organization (Sort, Scale Slider, View Modes) */}
      <div className="center-toolbar-right">
        {/* Sort Controls */}
        <div className="header-control-group">
          <select
            value={sortField}
            onChange={(e) => onSortFieldChange(e.target.value as SortField)}
            className="header-select"
            title="Sort Field"
          >
            <option value="createdAt">Date Created</option>
            <option value="modifiedAt">Date Modified</option>
            <option value="name">Name</option>
            <option value="size">Size</option>
            <option value="category">Type</option>
            <option value="rating">Rating</option>
            <option value="default">Scan Order</option>
          </select>

          <button
            className="header-icon-btn"
            onClick={() => onSortOrderChange(sortOrder === 'asc' ? 'desc' : 'asc')}
            title={`Sort ${sortOrder === 'asc' ? 'Descending' : 'Ascending'}`}
          >
            {sortOrder === 'asc' ? <ArrowUp size={13} /> : <ArrowDown size={13} />}
          </button>
        </div>

        {/* Scale Slider */}
        <div className="header-control-group zoom-group">
          <span className="text-[10px] text-slate-400 font-mono">Scale</span>
          <input
            type="range"
            min={120}
            max={340}
            value={cardSize}
            onChange={(e) => onCardSizeChange(parseInt(e.target.value, 10))}
            className="header-zoom-slider"
            title="Adjust Grid & List Element Scale"
          />
        </div>

        {/* View Mode Switcher */}
        <div className="header-control-group">
          <button
            className={`header-icon-btn ${viewMode === 'grid' ? 'active' : ''}`}
            onClick={() => onViewModeChange('grid')}
            title="Grid View (Thumbnails)"
          >
            <LayoutGrid size={15} />
          </button>
          <button
            className={`header-icon-btn ${viewMode === 'list' ? 'active' : ''}`}
            onClick={() => onViewModeChange('list')}
            title="Regular List (with Thumbnails)"
          >
            <List size={15} />
          </button>
          <button
            className={`header-icon-btn ${viewMode === 'list-compact' ? 'active' : ''}`}
            onClick={() => onViewModeChange('list-compact')}
            title="Compact List (no Thumbnails)"
          >
            <AlignJustify size={15} />
          </button>
        </div>
      </div>
    </div>
  );
};

