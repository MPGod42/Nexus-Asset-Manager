import React, { useRef, useState, useEffect, useCallback } from 'react';
import { getAssetAPI } from '../lib/assetApi';
import { Asset, AssetMetadata } from '../types/asset';
import { toAssetUrl } from '../utils/assetUrl';
import { postExplorerMessage } from '../explorer/bridge';
import { 
  Play, 
  Pause, 
  Volume2, 
  VolumeX, 
  RotateCcw, 
  Maximize, 
  Repeat, 
  Film, 
  AlertCircle,
  ExternalLink,
  FolderOpen,
  Camera,
  Check
} from 'lucide-react';

export const VideoPreview: React.FC<{ asset: Asset; onUpdateMetadata?: (m: Partial<AssetMetadata>) => void }> = ({ asset, onUpdateMetadata }) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const sliderRef = useRef<HTMLInputElement>(null);
  const timeLabelRef = useRef<HTMLSpanElement>(null);
  const currentTimeRef = useRef(0);
  const lastUiTimeRef = useRef(0);

  const [isPlaying, setIsPlaying] = useState(false);
  const [duration, setDuration] = useState(0);
  const [volume, setVolume] = useState(1);
  const [isMuted, setIsMuted] = useState(false);
  const [isLooping, setIsLooping] = useState(true);
  const [playbackRate, setPlaybackRate] = useState(1);
  const [error, setError] = useState<string | null>(null);
  const [videoMeta, setVideoMeta] = useState<{ width: number; height: number; duration: number } | null>(null);
  const [isCaptured, setIsCaptured] = useState(false);
  const [resolvedSrc, setResolvedSrc] = useState<string>('');
  const [isLoadingMedia, setIsLoadingMedia] = useState<boolean>(false);
  const [hasAttemptedTranscode, setHasAttemptedTranscode] = useState(false);

  const isMountedRef = useRef(true);
  const currentAssetPathRef = useRef(asset.path);
  currentAssetPathRef.current = asset.path;

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
      const v = videoRef.current;
      if (v) {
        try {
          v.pause();
          v.removeAttribute('src');
          v.load();
        } catch {
          // ignore teardown errors
        }
      }
    };
  }, []);

  useEffect(() => {
    let isCancelled = false;
    setIsPlaying(false);
    currentTimeRef.current = 0;
    setDuration(0);
    setVideoMeta(null);
    if (sliderRef.current) sliderRef.current.value = '0';
    if (timeLabelRef.current) timeLabelRef.current.textContent = '0:00';
    setError(null);
    setHasAttemptedTranscode(false);
    const prevVideo = videoRef.current;
    if (prevVideo) {
      prevVideo.pause();
      prevVideo.currentTime = 0;
      prevVideo.playbackRate = playbackRate;
    }

    const loadMedia = async () => {
      const api = getAssetAPI();
      const directUrl = toAssetUrl(asset.path);
      const ext = asset.extension.toLowerCase().replace('.', '');

      // Browser-native playable containers (Edge/Chromium supports MP4, WebM,
      // OGV, M4V, MOV, and MKV directly with HTTP Range streaming). Only fall
      // back to FFmpeg if the browser actually rejects the codec in onError.
      const isNativeContainer =
        ext === 'mp4' ||
        ext === 'webm' ||
        ext === 'ogv' ||
        ext === 'm4v' ||
        ext === 'mov' ||
        ext === 'mkv';

      if (isNativeContainer) {
        if (!isCancelled) {
          setResolvedSrc(directUrl);
          setIsLoadingMedia(false);
        }
        return;
      }

      if (api?.getPlayableMediaUrl) {
        setIsLoadingMedia(true);
        try {
          const playable = await api.getPlayableMediaUrl(asset.path);
          if (!isCancelled) {
            setResolvedSrc(playable || directUrl);
            setIsLoadingMedia(false);
          }
        } catch (e) {
          if (!isCancelled) {
            setResolvedSrc(directUrl);
            setIsLoadingMedia(false);
          }
        }
      } else {
        if (!isCancelled) {
          setResolvedSrc(directUrl);
          setIsLoadingMedia(false);
        }
      }
    };

    loadMedia();

    return () => {
      isCancelled = true;
      const v = videoRef.current;
      if (v) {
        try {
          v.pause();
          v.removeAttribute('src');
          v.load();
        } catch {
          // ignore teardown errors
        }
      }
    };
  }, [asset.id, asset.path]);

  const handleLoadedMetadata = (e: React.SyntheticEvent<HTMLVideoElement>) => {
    const v = e.currentTarget;
    const dur = v.duration || 0;
    const meta = {
      width: v.videoWidth,
      height: v.videoHeight,
      duration: dur
    };
    setDuration(dur);
    if (sliderRef.current) sliderRef.current.max = String(dur || 100);
    setVideoMeta(meta);
    if (onUpdateMetadata) {
      onUpdateMetadata({
        video: meta
      });
    }
  };

  const handleTimeUpdate = () => {
    if (!videoRef.current) return;
    const t = videoRef.current.currentTime;
    currentTimeRef.current = t;
    if (sliderRef.current) sliderRef.current.value = String(t);
    const now = performance.now();
    if (now - lastUiTimeRef.current < 100) return;
    lastUiTimeRef.current = now;
    if (timeLabelRef.current) timeLabelRef.current.textContent = formatTime(t);
  };

  const togglePlay = () => {
    if (!videoRef.current) return;
    if (videoRef.current.paused) {
      videoRef.current.play().then(() => setIsPlaying(true)).catch(() => {});
    } else {
      videoRef.current.pause();
      setIsPlaying(false);
    }
  };

  const handleSeek = (e: React.ChangeEvent<HTMLInputElement>) => {
    const time = parseFloat(e.target.value);
    currentTimeRef.current = time;
    if (timeLabelRef.current) timeLabelRef.current.textContent = formatTime(time);
    if (videoRef.current) {
      videoRef.current.currentTime = time;
    }
  };

  const handleVolumeChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const val = parseFloat(e.target.value);
    setVolume(val);
    if (videoRef.current) {
      videoRef.current.volume = val;
      videoRef.current.muted = val === 0;
    }
    setIsMuted(val === 0);
  };

  const toggleMute = () => {
    if (!videoRef.current) return;
    const nextMute = !isMuted;
    videoRef.current.muted = nextMute;
    setIsMuted(nextMute);
  };

  const handleSpeedChange = (speed: number) => {
    setPlaybackRate(speed);
    if (videoRef.current) {
      videoRef.current.playbackRate = speed;
    }
  };

  const toggleFullscreen = () => {
    if (!containerRef.current) return;
    if (document.fullscreenElement) {
      document.exitFullscreen().catch(() => {});
    } else {
      containerRef.current.requestFullscreen().catch(() => {});
    }
  };

  const formatTime = (secs: number) => {
    if (isNaN(secs) || secs < 0) return '0:00';
    const m = Math.floor(secs / 60);
    const s = Math.floor(secs % 60);
    return `${m}:${s < 10 ? '0' : ''}${s}`;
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

  const handleCaptureCurrentFrame = (e?: React.MouseEvent) => {
    e?.stopPropagation();
    if (!videoRef.current) return;
    const video = videoRef.current;
    const vw = video.videoWidth;
    const vh = video.videoHeight;
    if (!vw || !vh) return;

    try {
      const targetSize = 280;
      const canvas = document.createElement('canvas');
      canvas.width = targetSize;
      canvas.height = targetSize;
      const ctx = canvas.getContext('2d');
      if (!ctx) return;

      ctx.fillStyle = '#0f172a';
      ctx.fillRect(0, 0, targetSize, targetSize);

      const scale = Math.min(targetSize / vw, targetSize / vh);
      const dw = Math.round(vw * scale);
      const dh = Math.round(vh * scale);
      const dx = Math.round((targetSize - dw) / 2);
      const dy = Math.round((targetSize - dh) / 2);

      ctx.drawImage(video, dx, dy, dw, dh);
      const dataUrl = canvas.toDataURL('image/webp', 0.88);

      window.dispatchEvent(
        new CustomEvent('asset-thumbnail-captured', {
          detail: { assetId: asset.id, dataUrl, isCustom: true }
        })
      );

      setIsCaptured(true);
      setTimeout(() => setIsCaptured(false), 2000);
    } catch (err) {
      console.warn('Failed to capture video frame:', err);
    }
  };

  const handleVideoError = async () => {
    if (!isMountedRef.current || !resolvedSrc) return;
    const failedPath = asset.path;
    const api = getAssetAPI();
    if (!hasAttemptedTranscode && api?.getPlayableMediaUrl) {
      setHasAttemptedTranscode(true);
      setIsLoadingMedia(true);
      setError(null);
      try {
        const transcodeUrl = await api.getPlayableMediaUrl(failedPath, true);
        if (!isMountedRef.current || currentAssetPathRef.current !== failedPath) return;
        if (transcodeUrl && transcodeUrl !== resolvedSrc) {
          setResolvedSrc(transcodeUrl);
          setIsLoadingMedia(false);
          return;
        }
      } catch (err) {
        console.warn('Transcode fallback failed:', err);
      }
      if (!isMountedRef.current || currentAssetPathRef.current !== failedPath) return;
      setIsLoadingMedia(false);
    }
    if (!isMountedRef.current || currentAssetPathRef.current !== failedPath) return;
    const msg = 'Cannot decode video stream or unsupported codec. You can launch it with your system video player.';
    postExplorerMessage('nexus-preview', 'error', { message: `video load: ${msg}`, url: resolvedSrc, path: failedPath });
    setError(msg);
  };

  return (
    <div className="preview-video-container" ref={containerRef}>
      {/* Video Viewport */}
      <div className="preview-video-viewport" onClick={togglePlay}>
        {isLoadingMedia && (
          <div className="video-loading-overlay">
            <div className="video-loading-spinner" />
            <span className="video-loading-text">Preparing video stream...</span>
          </div>
        )}

        {resolvedSrc && (
          <video
            ref={videoRef}
            src={resolvedSrc}
            preload="metadata"
            loop={isLooping}
            className="preview-video-element"
            onLoadedMetadata={handleLoadedMetadata}
            onTimeUpdate={handleTimeUpdate}
            onPlay={() => setIsPlaying(true)}
            onPause={() => setIsPlaying(false)}
            onError={handleVideoError}
          />
        )}

        {/* Video HUD Badge */}
        {videoMeta && !error && (
          <div className="preview-video-hud">
            <span>{videoMeta.width} × {videoMeta.height}</span>
            <span className="hud-dot">•</span>
            <span>{formatTime(videoMeta.duration)}</span>
            <span className="hud-dot">•</span>
            <span>{asset.extension.toUpperCase().replace('.', '')}</span>
          </div>
        )}

        {/* Play/Pause Overlay indicator when paused */}
        {!isPlaying && !error && (
          <div className="video-play-overlay">
            <div className="video-play-circle">
              <Play size={24} className="video-play-icon" />
            </div>
          </div>
        )}

        {/* Error Overlay */}
        {error && (
          <div className="preview-error-overlay" onClick={(e) => e.stopPropagation()}>
            <AlertCircle size={28} className="text-red-400" />
            <p>{error}</p>
            <div className="flex gap-2 mt-2">
              <button className="header-primary-action-btn" onClick={handleOpenExternal}>
                <ExternalLink size={13} />
                <span>Open in System Player</span>
              </button>
              <button className="sidebar-action-btn" onClick={handleOpenInExplorer}>
                <FolderOpen size={13} />
                <span>Show in Explorer</span>
              </button>
            </div>
          </div>
        )}
      </div>

      {/* Modern Custom Video Controls Bar */}
      <div className="video-custom-controls">
        {/* Scrubber Timeline */}
        <div className="video-scrubber-row">
          <span className="video-time-text" ref={timeLabelRef}>0:00</span>
          <input
            ref={sliderRef}
            type="range"
            min={0}
            max={duration || 100}
            step={0.1}
            defaultValue={0}
            onChange={handleSeek}
            className="video-scrubber-slider"
          />
          <span className="video-time-text">{formatTime(duration)}</span>
        </div>

        {/* Controls Row */}
        <div className="video-actions-row">
          <div className="video-left-actions">
            <button className="toolbar-icon-btn" onClick={togglePlay} title={isPlaying ? 'Pause' : 'Play'}>
              {isPlaying ? <Pause size={16} /> : <Play size={16} />}
            </button>

            <button 
              className="toolbar-icon-btn" 
              onClick={() => {
                if (videoRef.current) videoRef.current.currentTime = Math.max(0, currentTimeRef.current - 5);
              }}
              title="Rewind 5s"
            >
              <RotateCcw size={14} />
            </button>

            <div className="volume-group ml-1">
              <button className="toolbar-icon-btn" onClick={toggleMute} title={isMuted ? 'Unmute' : 'Mute'}>
                {isMuted || volume === 0 ? <VolumeX size={15} /> : <Volume2 size={15} />}
              </button>
              <input
                type="range"
                min={0}
                max={1}
                step={0.05}
                value={isMuted ? 0 : volume}
                onChange={handleVolumeChange}
                className="volume-slider"
              />
            </div>
          </div>

          <div className="video-right-actions">
            {/* Speed selection */}
            <select
              className="toolbar-select"
              value={playbackRate}
              onChange={(e) => handleSpeedChange(parseFloat(e.target.value))}
              title="Playback Speed"
            >
              <option value={0.5}>0.5×</option>
              <option value={1}>1.0×</option>
              <option value={1.25}>1.25×</option>
              <option value={1.5}>1.5×</option>
              <option value={2}>2.0×</option>
            </select>

            {/* Capture Frame Snapshot */}
            <button
              className={`toolbar-icon-btn ${isCaptured ? 'active text-emerald-400' : ''}`}
              onClick={handleCaptureCurrentFrame}
              title={isCaptured ? 'Thumbnail Captured!' : 'Set Current Frame as Thumbnail'}
            >
              {isCaptured ? <Check size={14} className="text-emerald-400" /> : <Camera size={14} />}
            </button>

            {/* Loop Toggle */}
            <button
              className={`toolbar-icon-btn ${isLooping ? 'active' : ''}`}
              onClick={() => setIsLooping(!isLooping)}
              title="Toggle Loop"
            >
              <Repeat size={14} />
            </button>

            {/* Fullscreen */}
            <button className="toolbar-icon-btn" onClick={toggleFullscreen} title="Toggle Fullscreen">
              <Maximize size={14} />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
