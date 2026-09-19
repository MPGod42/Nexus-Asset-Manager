import React, { useEffect, useLayoutEffect, useRef, useState, useCallback, useMemo } from 'react';
import { getAssetAPI } from '../lib/assetApi';
import { thumbnailQueue } from '../services/thumbnailService';
import { Asset, Asset3DMetadata, AssetMetadata } from '../types/asset';
import {
  Box,
  RotateCw,
  Camera,
  Maximize2,
  Grid as GridIcon,
  Layers,
  Zap,
  Sparkles,
  AlertCircle,
  FolderOpen,
  ExternalLink,
  RefreshCw,
  Cpu,
  X
} from 'lucide-react';

import {
  loadModel3DSettings,
  saveModel3DSettings,
  ShadingMode,
  LightingPreset
} from '../services/settingsService';
import {
  queryHwndOccluded,
  subscribeHwndOcclusion,
  watchHwndOcclusionDom
} from '../utils/hwndOcclusion';
import { explorerWebView, parseExplorerMessage, postExplorerMessage } from '../explorer/bridge';

interface Viewport3DProps {
  asset: Asset;
  onUpdateMetadata?: (updates: Partial<AssetMetadata>) => void;
}

const DCC_FORMAT_NAMES: Record<string, string> = {
  blend: 'Blender Project File',
  max: '3ds Max Scene File',
  c4d: 'Cinema 4D Scene File',
  mb: 'Maya Binary Scene',
  ma: 'Maya ASCII Scene',
  usd: 'Universal Scene Description (USD)'
};

function cssRectToPhysical(el: HTMLElement): { x: number; y: number; w: number; h: number } {
  const r = el.getBoundingClientRect();
  const dpr = window.devicePixelRatio || 1;
  return {
    x: Math.round(r.left * dpr),
    y: Math.round(r.top * dpr),
    w: Math.round(r.width * dpr),
    h: Math.round(r.height * dpr)
  };
}

function postExplorer3DCommand(command: string, value?: unknown): void {
  postExplorerMessage('nexus-3d', command, value);
}

export const Model3DPreview: React.FC<Viewport3DProps> = ({ asset, onUpdateMetadata }) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const initial3DSettings = useMemo(() => loadModel3DSettings(), []);

  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [stats, setStats] = useState<Asset3DMetadata>({
    triangles: 0,
    vertices: 0,
    meshCount: 0,
    materialCount: 0
  });

  const [shadingMode, setShadingMode] = useState<ShadingMode>(initial3DSettings.shadingMode);
  const [lightingPreset, setLightingPreset] = useState<LightingPreset>(initial3DSettings.lightingPreset);
  const [showGrid, setShowGrid] = useState(initial3DSettings.showGrid);
  const [autoRotate, setAutoRotate] = useState(initial3DSettings.autoRotate);
  const [reloadCounter, setReloadCounter] = useState(0);
  const explorerDragRef = useRef<{
    pointerId: number;
    x: number;
    y: number;
    action: 'orbit' | 'pan';
  } | null>(null);

  const isCancelledRef = useRef(false);
  const loadGenRef = useRef(0);
  const onUpdateMetadataRef = useRef(onUpdateMetadata);
  onUpdateMetadataRef.current = onUpdateMetadata;
  const [hasGeometry, setHasGeometry] = useState(false);
  const hideNativeRef = useRef(true);
  const lastHiddenRef = useRef(true);
  const attachReadyRef = useRef(Promise.resolve());
  const assetPathRef = useRef(asset.path);
  assetPathRef.current = asset.path;
  const shadingModeRef = useRef(shadingMode);
  const lightingPresetRef = useRef(lightingPreset);
  const showGridRef = useRef(showGrid);
  const autoRotateRef = useRef(autoRotate);
  shadingModeRef.current = shadingMode;
  lightingPresetRef.current = lightingPreset;
  showGridRef.current = showGrid;
  autoRotateRef.current = autoRotate;

  const ext = asset.extension.toLowerCase().replace('.', '');
  const isExplorerPreview = Boolean((window as unknown as { __NEXUS_EXPLORER_PREVIEW__?: unknown }).__NEXUS_EXPLORER_PREVIEW__);
  const isDCCProject = ['blend', 'max', 'c4d', 'mb', 'ma', 'usd'].includes(ext);
  const hideNative = Boolean(error) || (loading && !hasGeometry);
  hideNativeRef.current = hideNative;

  const handleCancelLoading = useCallback(() => {
    isCancelledRef.current = true;
    loadGenRef.current += 1;
    setLoading(false);
  }, []);

  useEffect(() => {
    if (!loading) return;
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        handleCancelLoading();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [loading, handleCancelLoading]);

  const syncBounds = useCallback(() => {
    const api = getAssetAPI();
    const el = containerRef.current;
    if (!api?.viewport3dSetBounds) return;
    // Native child HWND sits above WebView2; hide it while HTML overlays
    // (settings, confirms, overlapping context menus) cover this canvas.
    const occluded = queryHwndOccluded(el);
    const hide = hideNativeRef.current || occluded || !el;
    if (hide) {
      if (lastHiddenRef.current) return;
      lastHiddenRef.current = true;
      api.viewport3dSetBounds({ x: 0, y: 0, w: 0, h: 0 }).catch(() => {});
      return;
    }
    lastHiddenRef.current = false;
    api.viewport3dSetBounds(cssRectToPhysical(el)).catch(() => {});
  }, []);

  useEffect(() => {
    if (!isExplorerPreview) return;
    const webview = explorerWebView();
    if (!webview?.addEventListener) return;
    const onMessage = (event: { data: unknown }) => {
      const value = parseExplorerMessage(event.data);
      if (!value || value.type !== 'nexus-3d' || value.command !== 'stats') return;
      const statsValue = (value.value || value.payload || {}) as Asset3DMetadata;
      setStats({
        triangles: Number(statsValue.triangles) || 0,
        vertices: Number(statsValue.vertices) || 0,
        meshCount: Number(statsValue.meshCount) || 0,
        materialCount: Number(statsValue.materialCount) || 0,
        bounds: statsValue.bounds
      });
      setHasGeometry(true);
      setLoading(false);
    };
    webview.addEventListener('message', onMessage);
    return () => webview.removeEventListener?.('message', onMessage);
  }, [isExplorerPreview]);

  useEffect(() => {
    if (isDCCProject) return;
    if (isExplorerPreview) {
      setHasGeometry(true);
      setLoading(false);
      return;
    }
    const api = getAssetAPI();
    if (!api?.viewport3dAttach) {
      setError('Native Vulkan viewport is not available.');
      setLoading(false);
      return;
    }

    thumbnailQueue.setPause3d(true);
    let settleAttach: () => void = () => {};
    attachReadyRef.current = new Promise<void>((resolve) => {
      settleAttach = resolve;
    });
    api.viewport3dAttach()
      .then(() => {
        api.viewport3dSetShading(shadingMode).catch(() => {});
        api.viewport3dSetLighting(lightingPreset).catch(() => {});
        api.viewport3dSetGrid(showGrid).catch(() => {});
        api.viewport3dSetAutoRotate(autoRotate).catch(() => {});
        syncBounds();
      })
      .catch(() => {})
      .finally(() => settleAttach());

    const pushBounds = () => syncBounds();
    const el = containerRef.current;
    const ro = el ? new ResizeObserver(pushBounds) : null;
    if (el && ro) ro.observe(el);
    window.addEventListener('resize', pushBounds);
    const unsubOcc = subscribeHwndOcclusion(pushBounds);
    const unwatchDom = watchHwndOcclusionDom(pushBounds);

    // Explicit thumbnail regen needs the offscreen GPU. Detach the live
    // viewport for that burst, then put it back so the inspector is unchanged.
    let yielded = false;
    const onYield = () => {
      yielded = true;
      hideNativeRef.current = true;
      lastHiddenRef.current = true;
      api.viewport3dDetach?.()
        .catch(() => {})
        .finally(() => thumbnailQueue.notifyPreviewYielded());
    };
    const onResume = () => {
      if (!yielded) return;
      yielded = false;
      hideNativeRef.current = false;
      api.viewport3dAttach()
        .then(() => {
          api.viewport3dSetShading(shadingModeRef.current).catch(() => {});
          api.viewport3dSetLighting(lightingPresetRef.current).catch(() => {});
          api.viewport3dSetGrid(showGridRef.current).catch(() => {});
          api.viewport3dSetAutoRotate(autoRotateRef.current).catch(() => {});
          return api.viewport3dLoad?.(assetPathRef.current);
        })
        .then(() => {
          lastHiddenRef.current = true;
          syncBounds();
        })
        .catch(() => {});
    };
    window.addEventListener('thumbnail-preview-yield', onYield);
    window.addEventListener('thumbnail-preview-resume', onResume);

    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', pushBounds);
      window.removeEventListener('thumbnail-preview-yield', onYield);
      window.removeEventListener('thumbnail-preview-resume', onResume);
      unsubOcc();
      unwatchDom();
      thumbnailQueue.setPause3d(false);
      api.viewport3dDetach?.().catch(() => {});
    };
    // Attach once per mount; shading/grid are pushed in dedicated effects.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isDCCProject, isExplorerPreview, syncBounds]);

  useEffect(() => {
    if (isDCCProject) {
      setLoading(false);
      return;
    }
    if (isExplorerPreview) return;
    const api = getAssetAPI();
    if (!api?.viewport3dLoad) {
      setError('Native Vulkan viewport is not available.');
      setLoading(false);
      return;
    }

    const gen = ++loadGenRef.current;
    isCancelledRef.current = false;
    setHasGeometry(false);
    setLoading(true);
    setError(null);

    const path = asset.path;
    attachReadyRef.current.then(() => {
      if (gen !== loadGenRef.current || isCancelledRef.current) return;
      return api.viewport3dLoad(path);
    })
      .then((result) => {
        if (!result || gen !== loadGenRef.current || isCancelledRef.current) return;
        const bounds = {
          width: Number(result.boundsX.toFixed(2)),
          height: Number(result.boundsY.toFixed(2)),
          depth: Number(result.boundsZ.toFixed(2))
        };
        setStats({
          triangles: result.triangles,
          vertices: result.vertices,
          meshCount: result.meshCount,
          materialCount: 0,
          bounds
        });
        onUpdateMetadataRef.current?.({
          model3D: {
            triangles: result.triangles,
            vertices: result.vertices,
            meshCount: result.meshCount,
            bounds
          }
        });
        setHasGeometry(true);
        setLoading(false);
        requestAnimationFrame(() => syncBounds());
      })
      .catch((err) => {
        if (gen !== loadGenRef.current || isCancelledRef.current) return;
        setHasGeometry(false);
        setError(err?.message || String(err) || 'Could not load model');
        setLoading(false);
      });
    // onUpdateMetadata is read via ref so parent re-renders (metadata write-back,
    // library indexing) cannot retrigger a load of an already-loaded mesh.
    // Wait for attach so the first mesh is not applied to hwnd=0 (that present
    // was dropped, and with auto-rotate off nothing retried it).
  }, [asset.path, isDCCProject, isExplorerPreview, reloadCounter, syncBounds]);

  useEffect(() => {
    if (isDCCProject) return;
    const api = getAssetAPI();
    if (api?.viewport3dSetShading) api.viewport3dSetShading(shadingMode).catch(() => {});
    else if (isExplorerPreview) postExplorer3DCommand('shading', shadingMode);
  }, [shadingMode, isDCCProject, isExplorerPreview]);

  useEffect(() => {
    if (isDCCProject) return;
    const api = getAssetAPI();
    if (api?.viewport3dSetLighting) api.viewport3dSetLighting(lightingPreset).catch(() => {});
    else if (isExplorerPreview) postExplorer3DCommand('lighting', lightingPreset);
  }, [lightingPreset, isDCCProject, isExplorerPreview]);

  useEffect(() => {
    if (isDCCProject) return;
    const api = getAssetAPI();
    if (api?.viewport3dSetGrid) api.viewport3dSetGrid(showGrid).catch(() => {});
    else if (isExplorerPreview) postExplorer3DCommand('grid', showGrid);
  }, [showGrid, isDCCProject, isExplorerPreview]);

  useEffect(() => {
    if (isDCCProject) return;
    const api = getAssetAPI();
    if (api?.viewport3dSetAutoRotate) api.viewport3dSetAutoRotate(autoRotate).catch(() => {});
    else if (isExplorerPreview) postExplorer3DCommand('autoRotate', autoRotate);
  }, [autoRotate, isDCCProject, isExplorerPreview]);

  useLayoutEffect(() => {
    if (isDCCProject) return;
    syncBounds();
    // Intentionally runs after every commit so splitter drags update the child
    // HWND before paint, not after ResizeObserver + a GPU swapchain recreate.
  });

  const handleShadingChange = (mode: ShadingMode) => {
    setShadingMode(mode);
    saveModel3DSettings({ shadingMode: mode });
  };

  const handleLightingChange = (preset: LightingPreset) => {
    setLightingPreset(preset);
    saveModel3DSettings({ lightingPreset: preset });
  };

  const handleToggleGrid = () => {
    const next = !showGrid;
    setShowGrid(next);
    saveModel3DSettings({ showGrid: next });
  };

  const handleToggleAutoRotate = () => {
    const next = !autoRotate;
    setAutoRotate(next);
    saveModel3DSettings({ autoRotate: next });
  };

  const handleResetCamera = () => {
    const api = getAssetAPI();
    if (api?.viewport3dResetCamera) api.viewport3dResetCamera().catch(() => {});
    else if (isExplorerPreview) postExplorer3DCommand('resetCamera');
  };

  const handleExplorerPointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!isExplorerPreview || (event.button !== 0 && event.button !== 2)) return;
    event.preventDefault();
    explorerDragRef.current = {
      pointerId: event.pointerId,
      x: event.clientX,
      y: event.clientY,
      action: event.button === 2 ? 'pan' : 'orbit'
    };
    event.currentTarget.setPointerCapture(event.pointerId);
  };

  const handleExplorerPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    const drag = explorerDragRef.current;
    if (!isExplorerPreview || !drag || drag.pointerId !== event.pointerId) return;
    const dx = event.clientX - drag.x;
    const dy = event.clientY - drag.y;
    drag.x = event.clientX;
    drag.y = event.clientY;
    if (dx || dy) postExplorer3DCommand(drag.action, { x: dx, y: dy });
  };

  const handleExplorerPointerUp = (event: React.PointerEvent<HTMLDivElement>) => {
    if (explorerDragRef.current?.pointerId === event.pointerId) explorerDragRef.current = null;
  };

  useEffect(() => {
    if (!isExplorerPreview) return;
    const el = containerRef.current;
    if (!el) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      event.stopPropagation();
      // Browser wheel-up is negative; the native camera convention is
      // positive for wheel-up, which zooms toward the mesh.
      postExplorer3DCommand('zoom', -event.deltaY);
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [isExplorerPreview]);

  const handleExplorerWheel = (event: React.WheelEvent<HTMLDivElement>) => {
    if (!isExplorerPreview) return;
    event.preventDefault();
    event.stopPropagation();
    // Keep this fallback path aligned with the native Win32 wheel convention.
    postExplorer3DCommand('zoom', -event.deltaY);
  };

  const handleExplorerContextMenu = (event: React.MouseEvent<HTMLDivElement>) => {
    if (isExplorerPreview) event.preventDefault();
  };

  const handleCaptureSnapshot = async () => {
    const api = getAssetAPI();
    if (!api?.viewport3dSnapshot) return;
    try {
      const dataUrl = await api.viewport3dSnapshot();
      window.dispatchEvent(new CustomEvent('asset-thumbnail-captured', {
        detail: { assetId: asset.id, dataUrl, isCustom: true }
      }));
    } catch (_) {}
  };

  const handleOpenExternal = () => {
    getAssetAPI()?.openExternal?.(asset.path);
  };

  const handleOpenInExplorer = () => {
    getAssetAPI()?.openInExplorer?.(asset.path);
  };

  if (isDCCProject) {
    const formatLabel = DCC_FORMAT_NAMES[ext] || `${ext.toUpperCase()} Project File`;
    return (
      <div className="preview-dcc-card">
        <div className="dcc-icon-wrap">
          <Cpu size={32} />
        </div>
        <h3 className="dcc-title">{asset.name}</h3>
        <span className="dcc-badge">{formatLabel}</span>
        <p className="dcc-desc">
          This is a native DCC project file containing scene graphs and custom procedural shaders. Open directly in your 3D application to edit, or export to GLB/FBX for realtime viewport inspection.
        </p>

        <div className="flex gap-2 mt-2">
          <button className="header-primary-action-btn" onClick={handleOpenExternal}>
            <ExternalLink size={14} />
            <span>Open in Application</span>
          </button>
          <button className="sidebar-action-btn" onClick={handleOpenInExplorer}>
            <FolderOpen size={14} />
            <span>Show in Explorer</span>
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="preview-3d-wrapper">
      <div className="preview-3d-toolbar">
        <div className="toolbar-group">
          <button
            className={`toolbar-btn ${shadingMode === 'shaded' ? 'active' : ''}`}
            onClick={() => handleShadingChange('shaded')}
            title="Textured / PBR Shading"
          >
            <Sparkles size={14} />
            <span>Shaded</span>
          </button>
          <button
            className={`toolbar-btn ${shadingMode === 'wireframe' ? 'active' : ''}`}
            onClick={() => handleShadingChange('wireframe')}
            title="Wireframe Mesh"
          >
            <Layers size={14} />
            <span>Wire</span>
          </button>
          <button
            className={`toolbar-btn ${shadingMode === 'normals' ? 'active' : ''}`}
            onClick={() => handleShadingChange('normals')}
            title="Surface Normals"
          >
            <Zap size={14} />
            <span>Normals</span>
          </button>
          <button
            className={`toolbar-btn ${shadingMode === 'clay' ? 'active' : ''}`}
            onClick={() => handleShadingChange('clay')}
            title="Clay Matcap"
          >
            <Box size={14} />
            <span>Clay</span>
          </button>
        </div>

        <div className="toolbar-group">
          <select
            className="toolbar-select"
            value={lightingPreset}
            onChange={(e) => handleLightingChange(e.target.value as LightingPreset)}
            title="Lighting Environment"
          >
            <option value="studio">Studio Light</option>
            <option value="sunset">Warm Sunset</option>
            <option value="cyberpunk">Cyberpunk Neon</option>
            <option value="flat">Flat Ambient</option>
          </select>

          <button
            className={`toolbar-icon-btn ${showGrid ? 'active' : ''}`}
            onClick={handleToggleGrid}
            title="Toggle Grid Floor"
          >
            <GridIcon size={15} />
          </button>

          <button
            className={`toolbar-icon-btn ${autoRotate ? 'active' : ''}`}
            onClick={handleToggleAutoRotate}
            title="Toggle Turntable Rotation"
          >
            <RotateCw size={15} className={autoRotate ? 'spin-anim text-blue-400' : ''} />
          </button>

          <button
            className="toolbar-icon-btn"
            onClick={handleCaptureSnapshot}
            title="Capture Viewport as Thumbnail"
          >
            <Camera size={15} />
          </button>

          <button
            className="toolbar-icon-btn"
            onClick={handleResetCamera}
            title="Reset Camera View to Full Model"
          >
            <Maximize2 size={15} />
          </button>
        </div>
      </div>

      <div className="preview-3d-hud-bar">
        <div className="hud-metric">
          <span className="hud-label">Triangles</span>
          <span className="hud-val">{stats.triangles?.toLocaleString() || 0}</span>
        </div>
        <div className="hud-metric">
          <span className="hud-label">Vertices</span>
          <span className="hud-val">{stats.vertices?.toLocaleString() || 0}</span>
        </div>
        <div className="hud-metric">
          <span className="hud-label">Meshes</span>
          <span className="hud-val">{stats.meshCount || 1}</span>
        </div>
        {stats.bounds && (
          <div className="hud-metric">
            <span className="hud-label">Bounds (XYZ)</span>
            <span className="hud-val font-mono text-xs">
              {stats.bounds.width} × {stats.bounds.height} × {stats.bounds.depth}
            </span>
          </div>
        )}
      </div>

      <div
        className="preview-3d-canvas-container"
        ref={containerRef}
        onPointerDown={handleExplorerPointerDown}
        onPointerMove={handleExplorerPointerMove}
        onPointerUp={handleExplorerPointerUp}
        onPointerCancel={handleExplorerPointerUp}
        onPointerLeave={handleExplorerPointerUp}
        onWheel={handleExplorerWheel}
        onContextMenu={handleExplorerContextMenu}
        title={isExplorerPreview ? 'Drag to orbit · Right-drag to pan · Scroll to zoom' : undefined}
      >
        {isExplorerPreview && <div className="preview-3d-hit-layer" />}
        {loading && (
          <div className="preview-loading-overlay">
            <div className="spinner" />
            <span>Loading 3D Mesh ({asset.extension.toUpperCase().replace('.', '')})...</span>
            <button
              className="preview-loading-cancel-btn"
              onClick={handleCancelLoading}
              title="Interrupt Loading (Esc)"
            >
              <X size={14} />
              <span>Cancel (ESC)</span>
            </button>
          </div>
        )}

        {error && (
          <div className="preview-error-overlay">
            <AlertCircle size={28} className="text-red-400" />
            <p>{error}</p>
            <div className="flex gap-2 mt-2">
              <button
                className="sidebar-action-btn"
                onClick={() => setReloadCounter((c) => c + 1)}
              >
                <RefreshCw size={13} />
                <span>Retry</span>
              </button>
              <button
                className="header-primary-action-btn"
                onClick={handleOpenExternal}
              >
                <ExternalLink size={13} />
                <span>Open in App</span>
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
