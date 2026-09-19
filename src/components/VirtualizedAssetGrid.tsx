import React, { useRef, useMemo, useEffect, useState, useCallback } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { Asset, ViewMode } from '../types/asset';
import { AssetCard } from './AssetCard';
import { FolderPlus, Layers } from 'lucide-react';
import { thumbnailQueue } from '../services/thumbnailService';

interface VirtualizedGridProps {
  assets: Asset[];
  selectedAssetId: string | null;
  selectedAssetIds?: Set<string>;
  selectedAssets?: Asset[];
  onSelectAsset: (asset: Asset, e?: React.MouseEvent) => void;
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
  cardSize: number;
  onAddFolder: () => void;
  sidebarWidth?: number;
  inspectorWidth?: number;
  renamingAssetId?: string | null;
  onStartRename?: (assetId: string) => void;
  onCommitRename?: (assetId: string, newName: string) => void;
  onCancelRename?: () => void;
}

export const VirtualizedAssetGrid: React.FC<VirtualizedGridProps> = ({
  assets,
  selectedAssetId,
  selectedAssetIds = new Set(),
  selectedAssets = [],
  onSelectAsset,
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
  cardSize,
  onAddFolder,
  sidebarWidth,
  inspectorWidth,
  renamingAssetId,
  onStartRename,
  onCommitRename,
  onCancelRename
}) => {
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const observerRef = useRef<ResizeObserver | null>(null);
  const [containerWidth, setContainerWidth] = useState(800);

  const isGrid = viewMode === 'grid';
  const isCompactList = viewMode === 'list-compact';
  const isDetailedList = viewMode === 'list';

  const gap = isGrid ? 12 : isCompactList ? 2 : 4;

  const measureElement = useCallback((el: HTMLElement | null) => {
    if (!el) return;
    const computed = window.getComputedStyle(el);
    const padLeft = parseFloat(computed.paddingLeft) || 0;
    const padRight = parseFloat(computed.paddingRight) || 0;
    const usableWidth = el.clientWidth - padLeft - padRight;
    if (usableWidth > 0) {
      setContainerWidth((prev) => (Math.abs(prev - usableWidth) > 0.5 ? usableWidth : prev));
    }
  }, []);

  // Callback ref ensures ResizeObserver attaches as soon as the DOM node mounts (even after empty state)
  const setScrollContainerRef = useCallback((node: HTMLDivElement | null) => {
    scrollContainerRef.current = node;
    if (observerRef.current) {
      observerRef.current.disconnect();
      observerRef.current = null;
    }
    if (node) {
      measureElement(node);
      const observer = new ResizeObserver(() => {
        measureElement(node);
      });
      observer.observe(node);
      observerRef.current = observer;
    }
  }, [measureElement]);

  // Re-measure whenever layout dimensions, viewMode or assets change
  useEffect(() => {
    if (scrollContainerRef.current) {
      measureElement(scrollContainerRef.current);
    }
  }, [sidebarWidth, inspectorWidth, viewMode, assets.length, measureElement]);

  // Handle window resizing and unmount cleanup
  useEffect(() => {
    const handleWindowResize = () => {
      if (scrollContainerRef.current) {
        measureElement(scrollContainerRef.current);
      }
    };
    window.addEventListener('resize', handleWindowResize);
    return () => {
      window.removeEventListener('resize', handleWindowResize);
      if (observerRef.current) {
        observerRef.current.disconnect();
        observerRef.current = null;
      }
    };
  }, [measureElement]);

  // Calculate dynamic column count based on available width and card size slider (min 1, no max limit)
  const columnCount = useMemo(() => {
    if (!isGrid) return 1;
    const count = Math.floor((containerWidth + gap) / (cardSize + gap));
    return Math.max(1, count);
  }, [isGrid, cardSize, containerWidth, gap]);

  // Height per item row strictly controlled by cardSize scale slider
  const itemHeight = useMemo(() => {
    const scaleRatio = cardSize / 190;
    if (isCompactList) {
      return Math.max(28, Math.round(34 * Math.max(0.8, Math.min(1.8, scaleRatio))));
    }
    if (isDetailedList) {
      return Math.max(48, Math.round(58 * Math.max(0.8, Math.min(1.8, scaleRatio))));
    }
    // Proportional grid card height strictly based on slider scale: 4:3 aspect thumbnail + 58px info footer
    return Math.round(cardSize * 0.75 + 58);
  }, [isCompactList, isDetailedList, isGrid, cardSize]);

  const rowHeight = itemHeight + gap;
  const rowCount = Math.ceil(assets.length / columnCount);

  // TanStack Virtualizer for 100k+ assets scrolling
  const rowVirtualizer = useVirtualizer({
    count: rowCount,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: () => rowHeight,
    overscan: 4
  });

  // Re-measure virtual rows dynamically when container or column dimensions change
  useEffect(() => {
    rowVirtualizer.measure();
  }, [rowHeight, columnCount, rowCount, rowVirtualizer]);

  const virtualRows = rowVirtualizer.getVirtualItems();

  // Prioritize 3D models & videos currently visible on screen in thumbnail queue
  useEffect(() => {
    if (assets.length === 0 || virtualRows.length === 0) return;
    const visible: Asset[] = [];
    for (const vRow of virtualRows) {
      const startIndex = vRow.index * columnCount;
      for (let col = 0; col < columnCount; col++) {
        const assetIndex = startIndex + col;
        if (assetIndex < assets.length) {
          const item = assets[assetIndex];
          if (
            item &&
            (item.category === '3d' || item.category === 'video' || item.category === 'image' || item.category === 'audio') &&
            (!item.thumbnailUrl || item.thumbnailStatus !== 'ready')
          ) {
            visible.push(item);
          }
        }
      }
    }

    if (visible.length > 0) {
      thumbnailQueue.prioritizeVisible(visible);
    }
  }, [virtualRows, assets, columnCount]);

  if (assets.length === 0) {
    return (
      <div className="asset-grid-container" ref={setScrollContainerRef}>
        <div className="grid-empty-state">
          <div className="empty-icon-wrap">
            <Layers size={32} />
          </div>
          <h3 className="empty-title">No assets found</h3>
          <p className="empty-desc">
            Add folders from your computer to explore thousands of 3D models, textures, images, and documents at lightning speed.
          </p>
          <button className="header-primary-action-btn" onClick={onAddFolder}>
            <FolderPlus size={16} />
            <span>Mount Folder to Library</span>
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="asset-grid-container">
      {/* Sticky Table Header for List & Compact List Modes */}
      {!isGrid && (
        <div className="asset-table-header">
          <div className="table-col col-name">Name</div>
          <div className="table-col col-format">Format</div>
          <div className="table-col col-size">Size</div>
          <div className="table-col col-date">Date Modified</div>
          <div className="table-col col-action"></div>
        </div>
      )}

      {/* Virtualized Scroll Canvas */}
      <div
        ref={setScrollContainerRef}
        className={`virtual-grid-wrapper ${!isGrid ? 'is-list-mode' : ''}`}
      >
        <div
          style={{
            height: `${rowVirtualizer.getTotalSize()}px`,
            width: '100%',
            position: 'relative'
          }}
        >
          {virtualRows.map((virtualRow) => {
            const rowIndex = virtualRow.index;
            const startIndex = rowIndex * columnCount;

            return (
              <div
                key={virtualRow.key}
                style={{
                  position: 'absolute',
                  top: 0,
                  left: 0,
                  width: '100%',
                  height: `${itemHeight}px`,
                  transform: `translateY(${virtualRow.start}px)`,
                  display: isGrid ? 'flex' : 'block',
                  gap: isGrid ? `${gap}px` : undefined
                }}
              >
                {Array.from({ length: columnCount }).map((_, colIndex) => {
                  const assetIndex = startIndex + colIndex;
                  if (assetIndex >= assets.length) return null;
                  const asset = assets[assetIndex];

                  return (
                    <div
                      key={asset.id}
                      style={{
                        width: isGrid ? `${cardSize}px` : '100%',
                        height: `${itemHeight}px`,
                        flexShrink: 0
                      }}
                    >
                      <AssetCard
                        asset={asset}
                        isSelected={selectedAssetIds.has(asset.id) || selectedAssetId === asset.id}
                        selectedCount={selectedAssetIds.size}
                        selectedAssets={selectedAssets}
                        onSelect={onSelectAsset}
                        onContextMenuSelect={onContextMenuSelect}
                        onDoubleClick={onDoubleClick}
                        onToggleFavorite={onToggleFavorite}
                        onToggleFavoriteMulti={onToggleFavoriteMulti}
                        onDeleteAsset={onDeleteAsset}
                        onDeleteAssets={onDeleteAssets}
                        onOpenNativeAssets={onOpenNativeAssets}
                        onRegenerateThumbnails={onRegenerateThumbnails}
                        onRegenerateTags={onRegenerateTags}
                        onCopyPaths={onCopyPaths}
                        onOpenAISuggestions={onOpenAISuggestions}
                        viewMode={viewMode}
                        isRenaming={renamingAssetId === asset.id}
                        onStartRename={onStartRename}
                        onCommitRename={onCommitRename}
                        onCancelRename={onCancelRename}
                      />
                    </div>
                  );
                })}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
};

