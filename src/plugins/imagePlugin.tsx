import React, { useState, useRef, useEffect } from 'react';
import { getAssetAPI } from '../lib/assetApi';
import { Asset, AssetImageMetadata, AssetMetadata } from '../types/asset';
import { toAssetUrl } from '../utils/assetUrl';
import { postExplorerMessage } from '../explorer/bridge';
import { 
  ZoomIn, 
  ZoomOut, 
  Maximize, 
  RotateCw, 
  FlipHorizontal, 
  Eye, 
  AlertCircle,
  FolderOpen,
  ExternalLink
} from 'lucide-react';

interface ImagePreviewProps {
  asset: Asset;
  onUpdateMetadata?: (updates: Partial<AssetMetadata>) => void;
}

type ChannelMode = 'all' | 'red' | 'green' | 'blue' | 'grayscale' | 'invert';

export const ImagePreview: React.FC<ImagePreviewProps> = ({ asset, onUpdateMetadata }) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const imgRef = useRef<HTMLImageElement>(null);

  const [zoom, setZoom] = useState<number>(1);
  const [pan, setPan] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [isDragging, setIsDragging] = useState(false);
  const [dragStart, setDragStart] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  
  const [rotation, setRotation] = useState(0);
  const [flipH, setFlipH] = useState(false);
  const [channelMode, setChannelMode] = useState<ChannelMode>('all');
  const [showChecker, setShowChecker] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [resolvedSrc, setResolvedSrc] = useState<string>(() => toAssetUrl(asset.path));
  const [usedTranscode, setUsedTranscode] = useState(false);

  const [imgMeta, setImgMeta] = useState<AssetImageMetadata>({
    width: 0,
    height: 0,
    aspectRatio: 1
  });

  const BROWSER_IMAGE = ['png', 'apng', 'jpg', 'jpeg', 'jpe', 'jfif', 'pjpeg', 'pjp', 'webp', 'gif', 'svg', 'bmp', 'dib', 'ico', 'avif'];

  // Reset zoom & pan on asset change; convert non-browser formats via ffmpeg
  useEffect(() => {
    let cancelled = false;
    setZoom(1);
    setPan({ x: 0, y: 0 });
    setRotation(0);
    setFlipH(false);
    setChannelMode('all');
    setError(null);
    setUsedTranscode(false);

    const ext = asset.extension.toLowerCase().replace('.', '');
    const direct = toAssetUrl(asset.path);
    if (BROWSER_IMAGE.includes(ext)) {
      setResolvedSrc(direct);
      return;
    }

    const api = getAssetAPI();
    if (!api?.getPreviewImageUrl) {
      setResolvedSrc(direct);
      return;
    }
    setResolvedSrc(direct);
    api.getPreviewImageUrl(asset.path)
      .then((url) => {
        if (!cancelled && url) {
          setResolvedSrc(url);
          setUsedTranscode(url !== direct);
        }
      })
      .catch(() => {});

    return () => {
      cancelled = true;
    };
  }, [asset.id, asset.path, asset.extension]);

  const handleImageLoad = (e: React.SyntheticEvent<HTMLImageElement>) => {
    const img = e.currentTarget;
    const w = img.naturalWidth;
    const h = img.naturalHeight;
    const aspect = h > 0 ? parseFloat((w / h).toFixed(2)) : 1;
    const megapixels = parseFloat(((w * h) / 1000000).toFixed(2));

    const meta: AssetImageMetadata = {
      width: w,
      height: h,
      aspectRatio: aspect,
      megapixels
    };
    setImgMeta(meta);

    if (onUpdateMetadata) {
      onUpdateMetadata({ image: meta });
    }
  };

  const handleImageError = async () => {
    const api = getAssetAPI();
    if (!usedTranscode && api?.getPreviewImageUrl) {
      try {
        const preview = await api.getPreviewImageUrl(asset.path);
        if (preview && preview !== resolvedSrc) {
          setUsedTranscode(true);
          setResolvedSrc(preview);
          setError(null);
          return;
        }
      } catch {
        // fall through
      }
    }
    const ext = asset.extension.toUpperCase().replace('.', '');
    const msg = `Cannot preview ${ext} texture. You can open it in your image editor.`;
    postExplorerMessage('nexus-preview', 'error', { message: `image load: ${msg}`, url: resolvedSrc, path: asset.path });
    setError(msg);
  };

  // Wheel Zoom (centered on cursor)
  const handleWheel = (e: React.WheelEvent) => {
    e.preventDefault();
    const container = containerRef.current;
    if (!container) return;

    const rect = container.getBoundingClientRect();
    const mouseX = e.clientX - (rect.left + rect.width / 2);
    const mouseY = e.clientY - (rect.top + rect.height / 2);

    const zoomFactor = e.deltaY < 0 ? 1.2 : 0.833;
    const newZoom = Math.min(Math.max(zoom * zoomFactor, 0.05), 32);
    const scaleRatio = newZoom / zoom;

    // Anchor zoom directly at mouse cursor
    setPan({
      x: mouseX - (mouseX - pan.x) * scaleRatio,
      y: mouseY - (mouseY - pan.y) * scaleRatio
    });
    setZoom(newZoom);
  };

  const handleZoomChange = (factor: number) => {
    const newZoom = Math.min(Math.max(zoom * factor, 0.05), 32);
    const scaleRatio = newZoom / zoom;
    setPan((prev) => ({
      x: prev.x * scaleRatio,
      y: prev.y * scaleRatio
    }));
    setZoom(newZoom);
  };

  const handleMouseDown = (e: React.MouseEvent) => {
    if (e.button !== 0) return;
    setIsDragging(true);
    setDragStart({ x: e.clientX - pan.x, y: e.clientY - pan.y });
  };

  const handleMouseMove = (e: React.MouseEvent) => {
    if (isDragging) {
      setPan({
        x: e.clientX - dragStart.x,
        y: e.clientY - dragStart.y
      });
    }
  };

  const handleMouseUp = () => {
    setIsDragging(false);
  };

  const resetView = () => {
    setZoom(1);
    setPan({ x: 0, y: 0 });
    setRotation(0);
    setFlipH(false);
  };

  const fitToScreen = () => {
    if (!containerRef.current || !imgMeta.width || !imgMeta.height) return;
    const cw = containerRef.current.clientWidth - 40;
    const ch = containerRef.current.clientHeight - 40;
    const scale = Math.min(cw / imgMeta.width, ch / imgMeta.height, 1);
    setZoom(scale);
    setPan({ x: 0, y: 0 });
  };

  const getFilterStyle = (): string => {
    switch (channelMode) {
      case 'red':
        return 'contrast(160%) sepia(100%) hue-rotate(-50deg)';
      case 'green':
        return 'contrast(160%) sepia(100%) hue-rotate(50deg)';
      case 'blue':
        return 'contrast(160%) sepia(100%) hue-rotate(180deg)';
      case 'grayscale':
        return 'grayscale(100%)';
      case 'invert':
        return 'invert(100%)';
      default:
        return 'none';
    }
  };

  const handleOpenExternal = () => {
    const api = getAssetAPI();
    if (api?.openExternal) {
      api.openExternal(asset.path);
    }
  };

  const handleOpenInExplorer = () => {
    const api = getAssetAPI();
    if (api?.openInExplorer) {
      api.openInExplorer(asset.path);
    }
  };

  return (
    <div className="preview-image-wrapper">
      {/* Image Toolbar */}
      <div className="preview-image-toolbar">
        <div className="toolbar-group">
          <button className="toolbar-btn" onClick={() => handleZoomChange(1.3)} title="Zoom In">
            <ZoomIn size={14} />
            <span>{Math.round(zoom * 100)}%</span>
          </button>
          <button className="toolbar-icon-btn" onClick={() => handleZoomChange(0.7)} title="Zoom Out">
            <ZoomOut size={14} />
          </button>
          <button className="toolbar-icon-btn" onClick={resetView} title="1:1 Pixel View">
            <span style={{ fontSize: '10px', fontWeight: 600 }}>1:1</span>
          </button>
          <button className="toolbar-icon-btn" onClick={fitToScreen} title="Fit to Screen">
            <Maximize size={14} />
          </button>
        </div>

        <div className="toolbar-group">
          {/* Rotate & Flip */}
          <button className="toolbar-icon-btn" onClick={() => setRotation((r) => (r + 90) % 360)} title="Rotate 90°">
            <RotateCw size={14} />
          </button>
          <button className={`toolbar-icon-btn ${flipH ? 'active' : ''}`} onClick={() => setFlipH(!flipH)} title="Flip Horizontally">
            <FlipHorizontal size={14} />
          </button>

          {/* Color Channel Filters */}
          <select 
            className="toolbar-select"
            value={channelMode}
            onChange={(e) => setChannelMode(e.target.value as ChannelMode)}
            title="Channel Inspector"
          >
            <option value="all">Full RGB</option>
            <option value="red">Red Channel</option>
            <option value="green">Green Channel</option>
            <option value="blue">Blue Channel</option>
            <option value="grayscale">Grayscale</option>
            <option value="invert">Inverted</option>
          </select>

          {/* Background Pattern Toggle */}
          <button 
            className={`toolbar-icon-btn ${showChecker ? 'active' : ''}`}
            onClick={() => setShowChecker(!showChecker)}
            title="Toggle Alpha Checkerboard"
          >
            <Eye size={14} />
          </button>
        </div>
      </div>

      {/* Interactive Image Viewport */}
      <div 
        ref={containerRef}
        className={`preview-image-canvas ${showChecker ? 'checker-bg' : 'dark-bg'} ${isDragging ? 'is-dragging' : ''}`}
        onWheel={handleWheel}
        onMouseDown={handleMouseDown}
        onMouseMove={handleMouseMove}
        onMouseUp={handleMouseUp}
        onMouseLeave={handleMouseUp}
      >
        {!error && (
          <div 
            className="preview-image-transform-layer"
            style={{
              transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom}) rotate(${rotation}deg) scaleX(${flipH ? -1 : 1})`,
              filter: getFilterStyle()
            }}
          >
            <img 
              ref={imgRef}
              src={resolvedSrc}
              alt={asset.name}
              className="preview-image-element"
              draggable={false}
              onLoad={handleImageLoad}
              onError={handleImageError}
            />
          </div>
        )}

        {/* Error overlay for unsupported image containers (HDR, PSD, EXR, etc.) */}
        {error && (
          <div className="preview-error-overlay">
            <AlertCircle size={28} className="text-red-400" />
            <p>{error}</p>
            <div className="flex gap-2 mt-2">
              <button className="header-primary-action-btn" onClick={handleOpenExternal}>
                <ExternalLink size={13} />
                <span>Open in App</span>
              </button>
              <button className="sidebar-action-btn" onClick={handleOpenInExplorer}>
                <FolderOpen size={13} />
                <span>Show in Explorer</span>
              </button>
            </div>
          </div>
        )}

        {/* Floating HUD Meta Overlay */}
        {imgMeta.width && !error ? (
          <div className="preview-image-hud">
            <span>{imgMeta.width} × {imgMeta.height} px</span>
            <span className="hud-dot">•</span>
            <span>{imgMeta.megapixels} MP</span>
            <span className="hud-dot">•</span>
            <span>{asset.extension.toUpperCase().replace('.', '')}</span>
          </div>
        ) : null}
      </div>
    </div>
  );
};
