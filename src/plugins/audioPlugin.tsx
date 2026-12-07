import React, { useState, useRef, useEffect, useMemo, useCallback } from 'react';
import { getAssetAPI } from '../lib/assetApi';
import { Asset, AssetMetadata } from '../types/asset';
import { toAssetUrl } from '../utils/assetUrl';
import { postExplorerMessage } from '../explorer/bridge';
import { 
  Play, 
  Pause, 
  Volume2, 
  VolumeX, 
  Repeat, 
  Music, 
  AlertCircle,
  ExternalLink,
  FolderOpen,
  FastForward,
  Rewind,
  Activity,
  BarChart2,
  Sliders,
  RotateCcw,
  Sparkles,
  Layers,
  Radio
} from 'lucide-react';
import { 
  loadAudioSettings, 
  saveAudioSettings, 
  AudioVisualizerViewMode 
} from '../services/settingsService';
import { 
  parseWav, 
  analyzeTrackOffthread, 
  createAudioBuffer 
} from '../utils/audioDecoder';

interface AudioTrackInfo {
  formatName: string;
  sampleRate: number;
  channels: number;
  bitsPerSample?: number;
  duration: number;
  streaming?: boolean;
  linearPeaks: number[];
  logPeaks: number[];
  dbPeaks: number[];
  spectrogram: Float32Array[];
}

const EMPTY_PEAKS: number[] = [];
/** Files larger than 32 MiB stream via <audio> instead of decoding full PCM into RAM. */
const MAX_FULL_DECODE_BYTES = 32 * 1024 * 1024;

function formatTime(secs: number) {
  if (isNaN(secs) || secs < 0) return '0:00';
  const m = Math.floor(secs / 60);
  const s = Math.floor(secs % 60);
  return `${m}:${s < 10 ? '0' : ''}${s}`;
}

function createLayerCanvas(width: number, height: number, dpr: number): HTMLCanvasElement | null {
  const canvas = document.createElement('canvas');
  canvas.width = Math.max(1, Math.round(width * dpr));
  canvas.height = Math.max(1, Math.round(height * dpr));
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  return canvas;
}

function paintWaveformBars(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  viewMode: 'waveform' | 'waveform-log' | 'waveform-db',
  peaks: number[],
  played: boolean
) {
  const numBars = peaks.length > 0 ? peaks.length : 120;
  const barSpacing = width / numBars;
  const barWidth = Math.max(1.5, barSpacing - 1.2);

  if (viewMode === 'waveform' || viewMode === 'waveform-log') {
    const isLog = viewMode === 'waveform-log';
    const fallback = isLog ? 0.1 : 0.08;
    const heightFactor = isLog ? 0.88 : 0.86;
    const midY = height / 2;

    for (let i = 0; i < numBars; i++) {
      const peak = peaks[i] !== undefined ? peaks[i] : fallback;
      const barH = Math.max(3, peak * (height * heightFactor));
      const x = i * barSpacing;

      if (played) {
        const barGrad = ctx.createLinearGradient(0, midY - barH / 2, 0, midY + barH / 2);
        if (isLog) {
          barGrad.addColorStop(0, '#c084fc');
          barGrad.addColorStop(0.5, '#a855f7');
          barGrad.addColorStop(1, '#6366f1');
        } else {
          barGrad.addColorStop(0, '#60a5fa');
          barGrad.addColorStop(0.5, '#3b82f6');
          barGrad.addColorStop(1, '#2563eb');
        }
        ctx.fillStyle = barGrad;
      } else {
        ctx.fillStyle = 'rgba(148, 163, 184, 0.28)';
      }

      ctx.beginPath();
      ctx.roundRect(x, midY - barH / 2, barWidth, barH, 1.5);
      ctx.fill();
    }
    return;
  }

  for (let i = 0; i < numBars; i++) {
    const dbNorm = peaks[i] !== undefined ? peaks[i] : 0.05;
    const barH = Math.max(2, dbNorm * (height * 0.9));
    const x = i * barSpacing;
    const y = height - barH - 4;

    if (played) {
      const barGrad = ctx.createLinearGradient(0, y, 0, height);
      if (dbNorm > 0.88) {
        barGrad.addColorStop(0, '#f87171');
        barGrad.addColorStop(0.3, '#fbbf24');
        barGrad.addColorStop(1, '#34d399');
      } else {
        barGrad.addColorStop(0, '#38bdf8');
        barGrad.addColorStop(0.7, '#2563eb');
        barGrad.addColorStop(1, '#1e3a8a');
      }
      ctx.fillStyle = barGrad;
    } else {
      ctx.fillStyle = 'rgba(71, 85, 105, 0.35)';
    }

    ctx.beginPath();
    ctx.roundRect(x, y, barWidth, barH, [1.5, 1.5, 0, 0]);
    ctx.fill();
  }
}

function createSpectrogramOffscreenCanvas(spectrogram: Float32Array[]): HTMLCanvasElement | null {
  if (!spectrogram || spectrogram.length === 0) return null;
  const numSlices = spectrogram.length;
  const numBins = spectrogram[0].length;
  const offscreen = document.createElement('canvas');
  offscreen.width = numSlices;
  offscreen.height = numBins;
  const ctx = offscreen.getContext('2d');
  if (!ctx) return null;

  const imgData = ctx.createImageData(numSlices, numBins);
  const data = new Uint32Array(imgData.data.buffer);

  for (let s = 0; s < numSlices; s++) {
    const slice = spectrogram[s];
    for (let b = 0; b < numBins; b++) {
      const val = slice[b] || 0;
      const y = numBins - 1 - b;
      const pixelIdx = y * numSlices + s;

      let r = 0, g = 0, bCol = 0, a = Math.round(Math.max(0.18, val * 0.95) * 255);
      if (val < 0.25) {
        const t = val / 0.25;
        r = Math.round(15 + t * 90);
        g = Math.round(20 + t * 20);
        bCol = Math.round(60 + t * 180);
      } else if (val < 0.5) {
        const t = (val - 0.25) / 0.25;
        r = Math.round(105 - t * 85);
        g = Math.round(40 + t * 180);
        bCol = Math.round(240);
      } else if (val < 0.75) {
        const t = (val - 0.5) / 0.25;
        r = Math.round(20 + t * 230);
        g = Math.round(220 + t * 35);
        bCol = Math.round(240 - t * 200);
      } else {
        const t = (val - 0.75) / 0.25;
        r = 255;
        g = Math.round(255 - t * 160);
        bCol = Math.round(40 + t * 120);
      }

      data[pixelIdx] = (a << 24) | (bCol << 16) | (g << 8) | r;
    }
  }

  ctx.putImageData(imgData, 0, 0);
  return offscreen;
}

export const AudioPreview: React.FC<{ asset: Asset; onUpdateMetadata?: (m: Partial<AssetMetadata>) => void }> = ({ 
  asset, 
  onUpdateMetadata 
}) => {
  // Load persistent user preferences
  const initialSettings = useMemo(() => loadAudioSettings(), []);

  const [viewMode, setViewMode] = useState<AudioVisualizerViewMode>(initialSettings.viewMode || 'waveform');
  const [isPlaying, setIsPlaying] = useState(false);
  const [duration, setDuration] = useState(0);
  const [volume, setVolume] = useState(initialSettings.volume ?? 0.85);
  const [isMuted, setIsMuted] = useState(initialSettings.isMuted ?? false);
  const [isLooping, setIsLooping] = useState(initialSettings.isLooping ?? false);
  const [playbackRate, setPlaybackRate] = useState(initialSettings.playbackRate || 1);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [trackInfo, setTrackInfo] = useState<AudioTrackInfo | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const offscreenSpecCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const animFrameRef = useRef<number | null>(null);
  const titleContainerRef = useRef<HTMLDivElement | null>(null);
  const titleTextRef = useRef<HTMLSpanElement | null>(null);
  const [isTitleOverflowing, setIsTitleOverflowing] = useState(false);
  const tooltipRef = useRef<HTMLDivElement | null>(null);
  const tooltipTimeRef = useRef<HTMLSpanElement | null>(null);
  const tooltipDbRef = useRef<HTMLSpanElement | null>(null);
  const sliderRef = useRef<HTMLInputElement | null>(null);
  const timeLabelRef = useRef<HTMLSpanElement | null>(null);
  const remainingLabelRef = useRef<HTMLSpanElement | null>(null);

  const currentTimeRef = useRef(0);
  const hoverTimeRef = useRef<number | null>(null);
  const hoverDbRef = useRef<number | null>(null);
  const isPlayingRef = useRef(false);
  const isScrubbingRef = useRef(false);
  const viewModeRef = useRef(viewMode);
  const durationRef = useRef(0);
  const trackInfoRef = useRef<AudioTrackInfo | null>(null);
  const drawFrameRef = useRef<() => void>(() => {});
  const lastUiTimeRef = useRef(0);
  const waveformLayersRef = useRef<{
    viewMode: AudioVisualizerViewMode;
    peaks: number[] | null;
    width: number;
    height: number;
    dpr: number;
    played: HTMLCanvasElement;
    unplayed: HTMLCanvasElement;
  } | null>(null);

  isPlayingRef.current = isPlaying;
  viewModeRef.current = viewMode;
  durationRef.current = duration;
  trackInfoRef.current = trackInfo;

  // Keep references to avoid re-triggering effects
  const onUpdateMetadataRef = useRef(onUpdateMetadata);
  useEffect(() => {
    onUpdateMetadataRef.current = onUpdateMetadata;
  }, [onUpdateMetadata]);

  const volumeRef = useRef(volume);
  volumeRef.current = volume;
  const isMutedRef = useRef(isMuted);
  isMutedRef.current = isMuted;
  const isLoopingRef = useRef(isLooping);
  isLoopingRef.current = isLooping;
  const playbackRateRef = useRef(playbackRate);
  playbackRateRef.current = playbackRate;

  // Web Audio Graph + Streaming Audio Element References
  const audioCtxRef = useRef<AudioContext | null>(null);
  const gainNodeRef = useRef<GainNode | null>(null);
  const analyserRef = useRef<AnalyserNode | null>(null);
  const sourceNodeRef = useRef<AudioBufferSourceNode | null>(null);
  const audioBufferRef = useRef<AudioBuffer | null>(null);
  const streamAudioRef = useRef<HTMLAudioElement | null>(null);
  const mediaSourceRef = useRef<MediaElementAudioSourceNode | null>(null);
  const isStreamingModeRef = useRef<boolean>(false);
  const startTimeRef = useRef<number>(0);
  const pauseOffsetRef = useRef<number>(0);

  const ext = asset.extension.toLowerCase().replace('.', '');

  // Persist settings changes
  const updateViewMode = (mode: AudioVisualizerViewMode) => {
    setViewMode(mode);
    saveAudioSettings({ viewMode: mode });
  };

  const updateVolume = (v: number) => {
    setVolume(v);
    const muted = v === 0;
    setIsMuted(muted);
    if (gainNodeRef.current && audioCtxRef.current) {
      gainNodeRef.current.gain.setValueAtTime(muted ? 0 : v, audioCtxRef.current.currentTime);
    }
    if (streamAudioRef.current && !mediaSourceRef.current) {
      streamAudioRef.current.volume = v;
      streamAudioRef.current.muted = muted;
    }
    saveAudioSettings({ volume: v, isMuted: muted });
  };

  const toggleMute = () => {
    const next = !isMuted;
    setIsMuted(next);
    if (gainNodeRef.current && audioCtxRef.current) {
      gainNodeRef.current.gain.setValueAtTime(next ? 0 : volume, audioCtxRef.current.currentTime);
    }
    if (streamAudioRef.current && !mediaSourceRef.current) {
      streamAudioRef.current.muted = next;
    }
    saveAudioSettings({ isMuted: next });
  };

  const toggleLoop = () => {
    const next = !isLooping;
    setIsLooping(next);
    if (sourceNodeRef.current) {
      sourceNodeRef.current.loop = next;
    }
    if (streamAudioRef.current) {
      streamAudioRef.current.loop = next;
    }
    saveAudioSettings({ isLooping: next });
  };

  const updatePlaybackRate = (rate: number) => {
    setPlaybackRate(rate);
    if (sourceNodeRef.current && audioCtxRef.current) {
      sourceNodeRef.current.playbackRate.setValueAtTime(rate, audioCtxRef.current.currentTime);
    }
    if (streamAudioRef.current) {
      streamAudioRef.current.playbackRate = rate;
    }
    saveAudioSettings({ playbackRate: rate });
  };

  // Check if title overflows container for marquee scrolling
  useEffect(() => {
    const checkOverflow = () => {
      if (titleContainerRef.current && titleTextRef.current) {
        const isOverflow = titleTextRef.current.scrollWidth > titleContainerRef.current.clientWidth;
        setIsTitleOverflowing(isOverflow);
      }
    };
    checkOverflow();
    window.addEventListener('resize', checkOverflow);
    return () => window.removeEventListener('resize', checkOverflow);
  }, [asset.name]);

  // Stop currently playing source node and any streaming <audio> element
  const stopSourceNode = useCallback(() => {
    if (sourceNodeRef.current) {
      try {
        sourceNodeRef.current.onended = null;
        sourceNodeRef.current.stop();
        sourceNodeRef.current.disconnect();
      } catch (e) {
        // Source node may already be stopped
      }
      sourceNodeRef.current = null;
    }
    if (streamAudioRef.current) {
      try {
        streamAudioRef.current.pause();
      } catch {
        // ignore
      }
    }
  }, []);

  const teardownStreamAudio = useCallback(() => {
    if (mediaSourceRef.current) {
      try {
        mediaSourceRef.current.disconnect();
      } catch {
        // ignore
      }
      mediaSourceRef.current = null;
    }
    if (streamAudioRef.current) {
      try {
        streamAudioRef.current.onloadedmetadata = null;
        streamAudioRef.current.onended = null;
        streamAudioRef.current.onerror = null;
        streamAudioRef.current.pause();
        streamAudioRef.current.removeAttribute('src');
        streamAudioRef.current.load();
      } catch {
        // ignore
      }
      streamAudioRef.current = null;
    }
    isStreamingModeRef.current = false;
  }, []);

  // Ensure AudioContext and Gain/Analyser graph is initialized
  const getAudioContext = useCallback(() => {
    if (!audioCtxRef.current || audioCtxRef.current.state === 'closed') {
      const AudioCtx = window.AudioContext || (window as any).webkitAudioContext;
      const ctx = new AudioCtx();
      const gainNode = ctx.createGain();
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 512;
      analyser.smoothingTimeConstant = 0.75;

      gainNode.gain.setValueAtTime(isMutedRef.current ? 0 : volumeRef.current, ctx.currentTime);
      gainNode.connect(analyser);
      analyser.connect(ctx.destination);

      audioCtxRef.current = ctx;
      gainNodeRef.current = gainNode;
      analyserRef.current = analyser;
    }
    return audioCtxRef.current;
  }, []);

  // Always close AudioContext and release streaming media on unmount so music
  // can never keep playing after switching or exiting a preview.
  useEffect(() => {
    return () => {
      stopSourceNode();
      teardownStreamAudio();
      audioBufferRef.current = null;
      const ctx = audioCtxRef.current;
      audioCtxRef.current = null;
      gainNodeRef.current = null;
      analyserRef.current = null;
      if (ctx && ctx.state !== 'closed') {
        ctx.close().catch(() => {});
      }
    };
  }, [stopSourceNode, teardownStreamAudio]);

  // Load and decode audio file (or stream directly for large files)
  useEffect(() => {
    let isCancelled = false;
    let analysis: { cancel: () => void } | null = null;
    const abortController = new AbortController();
    setLoading(true);
    setError(null);
    setIsPlaying(false);
    currentTimeRef.current = 0;
    setDuration(0);
    setTrackInfo(null);
    waveformLayersRef.current = null;
    audioBufferRef.current = null;
    pauseOffsetRef.current = 0;
    if (sliderRef.current) sliderRef.current.value = '0';
    if (timeLabelRef.current) timeLabelRef.current.textContent = '0:00';
    if (remainingLabelRef.current) remainingLabelRef.current.textContent = '-0:00';
    if (tooltipRef.current) tooltipRef.current.style.display = 'none';
    stopSourceNode();
    teardownStreamAudio();

    const setupStreamingPlayback = (targetUrl: string) => {
      const audioEl = new Audio();
      audioEl.crossOrigin = 'anonymous';
      audioEl.preload = 'metadata';
      audioEl.loop = isLoopingRef.current;
      audioEl.playbackRate = playbackRateRef.current;
      audioEl.src = targetUrl;

      isStreamingModeRef.current = true;
      streamAudioRef.current = audioEl;

      try {
        const ctx = getAudioContext();
        const mediaSource = ctx.createMediaElementSource(audioEl);
        if (gainNodeRef.current) {
          mediaSource.connect(gainNodeRef.current);
        } else {
          mediaSource.connect(ctx.destination);
        }
        mediaSourceRef.current = mediaSource;
      } catch {
        // Fallback to direct HTMLAudioElement volume control if Web Audio hookup fails.
        audioEl.volume = volumeRef.current;
        audioEl.muted = isMutedRef.current;
      }

      audioEl.onloadedmetadata = () => {
        if (isCancelled) return;
        const dur = isFinite(audioEl.duration) ? audioEl.duration : 0;
        setDuration(dur);
        if (remainingLabelRef.current) remainingLabelRef.current.textContent = `-${formatTime(dur)}`;
        if (sliderRef.current) {
          sliderRef.current.max = String(dur || 100);
          sliderRef.current.value = '0';
        }
        setTrackInfo({
          formatName: `${ext.toUpperCase()} Stream`,
          sampleRate: audioCtxRef.current?.sampleRate || 48000,
          channels: 2,
          duration: dur,
          streaming: true,
          linearPeaks: EMPTY_PEAKS,
          logPeaks: EMPTY_PEAKS,
          dbPeaks: EMPTY_PEAKS,
          spectrogram: []
        });
        if (onUpdateMetadataRef.current && dur > 0 && (!asset.metadata?.audio?.duration || Math.abs((asset.metadata?.audio?.duration || 0) - dur) > 0.5)) {
          onUpdateMetadataRef.current({
            audio: {
              duration: dur,
              sampleRate: audioCtxRef.current?.sampleRate || 48000,
              channels: 2
            }
          });
        }
        setLoading(false);
      };

      audioEl.onended = () => {
        if (isCancelled || isLoopingRef.current) return;
        setIsPlaying(false);
        pauseOffsetRef.current = 0;
        currentTimeRef.current = 0;
        if (sliderRef.current) sliderRef.current.value = '0';
        if (timeLabelRef.current) timeLabelRef.current.textContent = '0:00';
        if (remainingLabelRef.current) {
          remainingLabelRef.current.textContent = `-${formatTime(durationRef.current)}`;
        }
      };

      audioEl.onerror = () => {
        if (isCancelled) return;
        const msg = 'Unsupported audio codec or unable to stream file.';
        postExplorerMessage('nexus-preview', 'error', { message: `audio stream: ${msg}`, url: targetUrl, path: asset.path });
        setError(msg);
        setLoading(false);
      };

      audioEl.load();
    };

    async function loadAudio() {
      try {
        const targetUrl = toAssetUrl(asset.path);
        if (!targetUrl) {
          throw new Error('Invalid audio path');
        }

        // Check size up front so huge multi-hundred-MB / multi-GB audio files
        // stream instantaneously without decoding gigabytes of PCM into RAM.
        let fileSize = asset.size || 0;
        if (fileSize <= 0) {
          try {
            const headRes = await fetch(targetUrl, {
              method: 'HEAD',
              signal: abortController.signal
            });
            if (isCancelled) return;
            const cl = headRes.headers.get('content-length');
            if (cl) fileSize = Number(cl) || 0;
          } catch {
            // HEAD optional; proceed to normal fetch.
          }
        }
        if (isCancelled) return;

        if (fileSize > MAX_FULL_DECODE_BYTES) {
          setupStreamingPlayback(targetUrl);
          return;
        }

        const response = await fetch(targetUrl, { signal: abortController.signal });
        if (!response.ok) {
          throw new Error(`Failed to load file: HTTP ${response.status}`);
        }
        const clHeader = Number(response.headers.get('content-length') || '0');
        if (clHeader > MAX_FULL_DECODE_BYTES) {
          abortController.abort();
          setupStreamingPlayback(targetUrl);
          return;
        }
        const arrayBuffer = await response.arrayBuffer();
        if (isCancelled) return;

        const ctx = getAudioContext();
        let decodedBuffer: AudioBuffer | null = null;
        let sampleRate = 44100;
        let channels = 2;
        let bitsPerSample = 16;
        let formatName = ext.toUpperCase();
        let channelData: Float32Array[] = [];

        // Try custom WAV decoder first for WAV files or non-standard bit depths
        if (ext === 'wav' || ext === 'wave') {
          const parsed = parseWav(arrayBuffer);
          if (parsed) {
            channelData = parsed.channelData;
            sampleRate = parsed.header.sampleRate;
            channels = parsed.header.channels;
            bitsPerSample = parsed.header.bitsPerSample;
            formatName = `WAV ${parsed.header.formatName}`;
            decodedBuffer = createAudioBuffer(ctx, channelData, sampleRate);
          }
        }

        // Standard decode for MP3, FLAC, OGG, AAC, and standard WAVs
        if (!decodedBuffer) {
          try {
            // Only clone buffer if WAV fallback might still be needed.
            const decodeInput = ext === 'wav' || ext === 'wave' ? arrayBuffer.slice(0) : arrayBuffer;
            decodedBuffer = await ctx.decodeAudioData(decodeInput);
            sampleRate = decodedBuffer.sampleRate;
            channels = decodedBuffer.numberOfChannels;
            channelData = [];
            for (let c = 0; c < channels; c++) {
              channelData.push(decodedBuffer.getChannelData(c));
            }
          } catch (decodeErr) {
            console.warn('Native decodeAudioData failed, checking fallbacks:', decodeErr);
            const parsedFallback = ext === 'wav' || ext === 'wave' ? parseWav(arrayBuffer) : null;
            if (parsedFallback) {
              channelData = parsedFallback.channelData;
              sampleRate = parsedFallback.header.sampleRate;
              channels = parsedFallback.header.channels;
              bitsPerSample = parsedFallback.header.bitsPerSample;
              formatName = `WAV ${parsedFallback.header.formatName}`;
              decodedBuffer = createAudioBuffer(ctx, channelData, sampleRate);
            } else {
              // Fall back to streaming <audio> element before giving up.
              setupStreamingPlayback(targetUrl);
              return;
            }
          }
        }

        if (isCancelled || !decodedBuffer) return;

        audioBufferRef.current = decodedBuffer;
        const dur = decodedBuffer.duration;
        setDuration(dur);
        if (remainingLabelRef.current) remainingLabelRef.current.textContent = `-${formatTime(dur)}`;
        if (sliderRef.current) {
          sliderRef.current.max = String(dur || 100);
          sliderRef.current.value = '0';
        }

        const job = analyzeTrackOffthread(channelData, sampleRate, {
          peakPoints: 280,
          specSlices: 240,
          specBins: 56
        });
        analysis = job;
        const { linearPeaks, logPeaks, dbPeaks, spectrogram } = await job.promise;
        if (isCancelled) return;
        offscreenSpecCanvasRef.current = createSpectrogramOffscreenCanvas(spectrogram);

        setTrackInfo({
          formatName,
          sampleRate,
          channels,
          bitsPerSample,
          duration: dur,
          linearPeaks,
          logPeaks,
          dbPeaks,
          spectrogram
        });

        if (onUpdateMetadataRef.current && (!asset.metadata?.audio?.duration || Math.abs((asset.metadata?.audio?.duration || 0) - dur) > 0.5)) {
          onUpdateMetadataRef.current({
            audio: {
              duration: dur,
              sampleRate,
              channels,
              bitrate: Math.round((sampleRate * channels * (bitsPerSample || 16)) / 1000)
            }
          });
        }

        setLoading(false);
      } catch (err: any) {
        if (!isCancelled && err?.name !== 'AbortError') {
          console.error('Audio loading error:', err);
          const msg = err.message || 'Cannot decode audio format or unsupported codec.';
          postExplorerMessage('nexus-preview', 'error', {
            message: `audio load: ${msg}`,
            url: toAssetUrl(asset.path),
            path: asset.path
          });
          setError(msg);
          setLoading(false);
        }
      }
    }

    loadAudio();

    return () => {
      isCancelled = true;
      abortController.abort();
      analysis?.cancel();
      stopSourceNode();
      teardownStreamAudio();
    };
  }, [asset.id, asset.path, asset.size, ext, getAudioContext, stopSourceNode, teardownStreamAudio]);

  // Start playback from a given offset
  const startPlaybackAt = useCallback((offset: number) => {
    if (isStreamingModeRef.current && streamAudioRef.current) {
      const audioEl = streamAudioRef.current;
      const ctx = audioCtxRef.current;
      if (ctx && ctx.state === 'suspended') {
        ctx.resume().catch(() => {});
      }
      const dur = isFinite(audioEl.duration) ? audioEl.duration : durationRef.current;
      const clampedOffset = Math.max(0, Math.min(offset, dur || offset));
      try {
        audioEl.currentTime = clampedOffset;
      } catch {
        // ignore seek before ready
      }
      audioEl.loop = isLoopingRef.current;
      audioEl.playbackRate = playbackRateRef.current;
      pauseOffsetRef.current = clampedOffset;
      audioEl.play().then(() => setIsPlaying(true)).catch(() => {});
      return;
    }

    const ctx = getAudioContext();
    const buffer = audioBufferRef.current;
    if (!ctx || !buffer) return;

    if (ctx.state === 'suspended') {
      ctx.resume();
    }

    stopSourceNode();

    const source = ctx.createBufferSource();
    source.buffer = buffer;
    source.loop = isLoopingRef.current;
    source.playbackRate.setValueAtTime(playbackRateRef.current, ctx.currentTime);

    if (gainNodeRef.current) {
      source.connect(gainNodeRef.current);
    }

    const clampedOffset = Math.max(0, Math.min(offset, buffer.duration));
    source.start(0, clampedOffset);
    startTimeRef.current = ctx.currentTime - (clampedOffset / playbackRateRef.current);
    pauseOffsetRef.current = clampedOffset;
    sourceNodeRef.current = source;
    setIsPlaying(true);

    source.onended = () => {
      if (!isLoopingRef.current) {
        setIsPlaying(false);
        pauseOffsetRef.current = 0;
        currentTimeRef.current = 0;
        if (sliderRef.current) sliderRef.current.value = '0';
        if (timeLabelRef.current) timeLabelRef.current.textContent = '0:00';
        if (remainingLabelRef.current) {
          remainingLabelRef.current.textContent = `-${formatTime(durationRef.current)}`;
        }
      }
    };
  }, [getAudioContext, stopSourceNode]);

  const syncTimeUi = (time: number, force = false) => {
    const now = performance.now();
    if (!force && now - lastUiTimeRef.current < 100) return;
    lastUiTimeRef.current = now;
    if (sliderRef.current) sliderRef.current.value = String(time);
    if (timeLabelRef.current) timeLabelRef.current.textContent = formatTime(time);
    const remaining = Math.max(0, durationRef.current - time);
    if (remainingLabelRef.current) remainingLabelRef.current.textContent = `-${formatTime(remaining)}`;
  };

  const togglePlay = () => {
    if (isPlaying) {
      stopSourceNode();
      setIsPlaying(false);
      syncTimeUi(currentTimeRef.current, true);
    } else {
      startPlaybackAt(pauseOffsetRef.current);
    }
  };

  const handleSeek = (time: number) => {
    const clamped = Math.max(0, Math.min(time, durationRef.current || 100));
    pauseOffsetRef.current = clamped;
    currentTimeRef.current = clamped;
    syncTimeUi(clamped, true);
    drawFrameRef.current();
    if (isPlayingRef.current) {
      startPlaybackAt(clamped);
    }
  };

  const handleSkip = (seconds: number) => {
    handleSeek(currentTimeRef.current + seconds);
  };

  const handleScrubInput = (time: number) => {
    const clamped = Math.max(0, Math.min(time, durationRef.current || 100));
    pauseOffsetRef.current = clamped;
    currentTimeRef.current = clamped;
    syncTimeUi(clamped, true);
    drawFrameRef.current();
  };

  const handleScrubEnd = () => {
    isScrubbingRef.current = false;
    if (isPlayingRef.current) {
      startPlaybackAt(currentTimeRef.current);
    }
  };

  // Canvas Mouse Interactions
  const handleCanvasClick = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (!canvasRef.current || !durationRef.current) return;
    const rect = canvasRef.current.getBoundingClientRect();
    const x = Math.max(0, Math.min(rect.width, e.clientX - rect.left));
    const seekTime = (x / rect.width) * durationRef.current;
    handleSeek(seekTime);
  };

  const showHoverTooltip = (time: number, db: number | null) => {
    const tooltip = tooltipRef.current;
    if (!tooltip) return;
    tooltip.style.display = 'flex';
    tooltip.style.left = `${Math.max(10, Math.min(90, (time / (durationRef.current || 1)) * 100))}%`;
    if (tooltipTimeRef.current) tooltipTimeRef.current.textContent = formatTime(time);
    if (tooltipDbRef.current) {
      if (db !== null) {
        tooltipDbRef.current.style.display = '';
        tooltipDbRef.current.textContent = `${db} dB`;
      } else {
        tooltipDbRef.current.style.display = 'none';
      }
    }
  };

  const hideHoverTooltip = () => {
    if (tooltipRef.current) tooltipRef.current.style.display = 'none';
  };

  const handleCanvasMouseMove = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (!canvasRef.current || !durationRef.current) return;
    const rect = canvasRef.current.getBoundingClientRect();
    const x = Math.max(0, Math.min(rect.width, e.clientX - rect.left));
    const time = (x / rect.width) * durationRef.current;
    hoverTimeRef.current = time;

    let db: number | null = null;
    if (viewModeRef.current === 'waveform-db') {
      const y = e.clientY - rect.top;
      const normalizedY = 1 - Math.max(0, Math.min(1, y / rect.height));
      db = Math.round(normalizedY * 60 - 60);
    }
    hoverDbRef.current = db;
    showHoverTooltip(time, db);
    if (!isPlayingRef.current) drawFrameRef.current();
  };

  const handleCanvasMouseLeave = () => {
    hoverTimeRef.current = null;
    hoverDbRef.current = null;
    hideHoverTooltip();
    if (!isPlayingRef.current) drawFrameRef.current();
  };

  // Render Visualizer: prerendered waveform layers + a single rAF loop that
  // never restarts on currentTime (avoids 60fps React + per-bar gradient work).
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d', { alpha: false, desynchronized: true }) || canvas.getContext('2d');
    if (!ctx) return;

    let isRunning = true;
    const fftData = new Uint8Array(128);
    const bgGradCache = { width: 0, height: 0, grad: null as CanvasGradient | null };

    const peaksForMode = (mode: AudioVisualizerViewMode, info: AudioTrackInfo | null): number[] => {
      if (!info) return EMPTY_PEAKS;
      if (mode === 'waveform-log') return info.logPeaks;
      if (mode === 'waveform-db') return info.dbPeaks;
      return info.linearPeaks;
    };

    const ensureWaveformLayers = (
      mode: 'waveform' | 'waveform-log' | 'waveform-db',
      peaks: number[],
      width: number,
      height: number,
      dpr: number
    ) => {
      const cached = waveformLayersRef.current;
      if (
        cached &&
        cached.viewMode === mode &&
        cached.peaks === peaks &&
        cached.width === width &&
        cached.height === height &&
        cached.dpr === dpr
      ) {
        return cached;
      }

      const playedCanvas = createLayerCanvas(width, height, dpr);
      const unplayedCanvas = createLayerCanvas(width, height, dpr);
      if (!playedCanvas || !unplayedCanvas) return null;
      const playedCtx = playedCanvas.getContext('2d');
      const unplayedCtx = unplayedCanvas.getContext('2d');
      if (!playedCtx || !unplayedCtx) return null;

      playedCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
      unplayedCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
      paintWaveformBars(playedCtx, width, height, mode, peaks, true);
      paintWaveformBars(unplayedCtx, width, height, mode, peaks, false);

      const next = { viewMode: mode, peaks, width, height, dpr, played: playedCanvas, unplayed: unplayedCanvas };
      waveformLayersRef.current = next;
      return next;
    };

    const drawStaticOverlays = (mode: AudioVisualizerViewMode, width: number, height: number) => {
      if (mode === 'waveform' || mode === 'waveform-log') {
        const midY = height / 2;
        ctx.strokeStyle = mode === 'waveform-log' ? 'rgba(168, 85, 247, 0.2)' : 'rgba(59, 130, 246, 0.18)';
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(0, midY);
        ctx.lineTo(width, midY);
        ctx.stroke();
        return;
      }

      if (mode === 'waveform-db') {
        const dbMarks = [
          { db: 0, label: '0 dB', yPct: 0.06 },
          { db: -6, label: '-6 dB', yPct: 0.20 },
          { db: -12, label: '-12 dB', yPct: 0.35 },
          { db: -24, label: '-24 dB', yPct: 0.58 },
          { db: -48, label: '-48 dB', yPct: 0.82 },
          { db: -60, label: '-60 dB', yPct: 0.96 }
        ];
        ctx.font = '9px "JetBrains Mono", monospace';
        ctx.textAlign = 'left';
        ctx.textBaseline = 'middle';
        for (const m of dbMarks) {
          const y = height * m.yPct;
          ctx.strokeStyle = m.db === 0 ? 'rgba(239, 68, 68, 0.4)' : 'rgba(148, 163, 184, 0.12)';
          ctx.lineWidth = 1;
          ctx.setLineDash([3, 4]);
          ctx.beginPath();
          ctx.moveTo(0, y);
          ctx.lineTo(width, y);
          ctx.stroke();
          ctx.setLineDash([]);
          ctx.fillStyle = m.db === 0 ? 'rgba(248, 113, 113, 0.7)' : 'rgba(148, 163, 184, 0.45)';
          ctx.fillText(m.label, 8, y);
        }
        return;
      }

      const freqBands = [
        { label: '16k', yPct: 0.10 },
        { label: '4k', yPct: 0.32 },
        { label: '1k', yPct: 0.55 },
        { label: '250', yPct: 0.76 },
        { label: '60', yPct: 0.94 }
      ];
      ctx.font = '9px "JetBrains Mono", monospace';
      ctx.textAlign = 'left';
      ctx.textBaseline = 'middle';
      for (const f of freqBands) {
        const y = height * f.yPct;
        ctx.strokeStyle = 'rgba(255, 255, 255, 0.1)';
        ctx.lineWidth = 1;
        ctx.setLineDash([2, 4]);
        ctx.beginPath();
        ctx.moveTo(0, y);
        ctx.lineTo(width, y);
        ctx.stroke();
        ctx.setLineDash([]);
        ctx.fillStyle = 'rgba(255, 255, 255, 0.6)';
        ctx.fillText(f.label, 8, y);
      }
    };

    const render = () => {
      if (!isRunning) return;

      if (isPlayingRef.current && !isScrubbingRef.current) {
        if (isStreamingModeRef.current && streamAudioRef.current) {
          const cur = streamAudioRef.current.currentTime || 0;
          pauseOffsetRef.current = cur;
          currentTimeRef.current = cur;
          syncTimeUi(cur);
        } else if (audioCtxRef.current) {
          const elapsed = (audioCtxRef.current.currentTime - startTimeRef.current) * playbackRateRef.current;
          const dur = durationRef.current;
          const cur = isLoopingRef.current && dur > 0 ? (elapsed % dur) : Math.min(elapsed, dur);
          pauseOffsetRef.current = cur;
          currentTimeRef.current = cur;
          syncTimeUi(cur);
        }
      }

      const dpr = window.devicePixelRatio || 1;
      const width = canvas.clientWidth;
      const height = canvas.clientHeight;
      if (width <= 0 || height <= 0) {
        if (isPlayingRef.current) animFrameRef.current = requestAnimationFrame(render);
        return;
      }

      const targetW = Math.max(1, Math.round(width * dpr));
      const targetH = Math.max(1, Math.round(height * dpr));
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }

      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

      if (!bgGradCache.grad || bgGradCache.width !== width || bgGradCache.height !== height) {
        const bgGrad = ctx.createLinearGradient(0, 0, 0, height);
        bgGrad.addColorStop(0, '#0a0e19');
        bgGrad.addColorStop(1, '#05070d');
        bgGradCache.grad = bgGrad;
        bgGradCache.width = width;
        bgGradCache.height = height;
      }
      ctx.fillStyle = bgGradCache.grad;
      ctx.fillRect(0, 0, width, height);

      const mode = viewModeRef.current;
      const info = trackInfoRef.current;
      const dur = durationRef.current;
      const progress = dur > 0 ? currentTimeRef.current / dur : 0;
      const progressX = progress * width;

      if (info?.streaming) {
        // Large-file streaming mode: render live FFT spectrum when playing, or a
        // lightweight progress rail when paused (zero full-track PCM decode).
        drawStaticOverlays('waveform', width, height);
        const analyser = analyserRef.current;
        if (analyser && isPlayingRef.current) {
          analyser.getByteFrequencyData(fftData);
          const barCount = 56;
          const barW = (width - 24) / barCount;
          for (let i = 0; i < barCount; i++) {
            const mag = fftData[Math.min(fftData.length - 1, i * 2)] / 255;
            const barH = Math.max(3, mag * (height * 0.72));
            const bx = 12 + i * barW;
            const by = (height - barH) / 2;
            ctx.fillStyle = bx <= progressX ? 'rgba(96, 165, 250, 0.85)' : 'rgba(148, 163, 184, 0.4)';
            ctx.fillRect(bx, by, Math.max(2, barW - 2), barH);
          }
        } else {
          ctx.fillStyle = 'rgba(148, 163, 184, 0.5)';
          ctx.font = '11px "Segoe UI", sans-serif';
          ctx.textAlign = 'center';
          ctx.textBaseline = 'middle';
          ctx.fillText('Streaming mode (large audio file) — press Play for live spectrum', width / 2, height / 2);
        }
      } else if (mode === 'spectrogram') {
        const offscreen = offscreenSpecCanvasRef.current;
        if (offscreen) {
          ctx.imageSmoothingEnabled = true;
          ctx.imageSmoothingQuality = 'high';
          ctx.drawImage(offscreen, 0, 0, width, height);
          if (progress < 1) {
            ctx.fillStyle = 'rgba(6, 9, 19, 0.45)';
            ctx.fillRect(progressX, 0, width - progressX, height);
          }
        }
        drawStaticOverlays(mode, width, height);

        const analyser = analyserRef.current;
        if (analyser && isPlayingRef.current) {
          analyser.getByteFrequencyData(fftData);
          const barCount = 48;
          const barW = (width - 60) / barCount;
          ctx.fillStyle = 'rgba(6, 182, 212, 0.55)';
          for (let i = 0; i < barCount; i++) {
            const mag = fftData[i * 2] / 255;
            const barH = mag * (height * 0.4);
            const bx = 30 + i * barW;
            const by = height - barH - 2;
            ctx.fillRect(bx, by, Math.max(1.5, barW - 1), barH);
          }
        }
      } else {
        const peaks = peaksForMode(mode, info);
        const layers = ensureWaveformLayers(mode, peaks, width, height, dpr);
        if (layers) {
          ctx.imageSmoothingEnabled = false;
          ctx.drawImage(layers.unplayed, 0, 0, width, height);
          if (progressX > 0) {
            ctx.save();
            ctx.beginPath();
            ctx.rect(0, 0, progressX, height);
            ctx.clip();
            ctx.drawImage(layers.played, 0, 0, width, height);
            ctx.restore();
          }
        }
        drawStaticOverlays(mode, width, height);
      }

      if (progress > 0 && progress <= 1) {
        ctx.strokeStyle = '#60a5fa';
        ctx.lineWidth = 2;
        ctx.shadowColor = '#3b82f6';
        ctx.shadowBlur = 8;
        ctx.beginPath();
        ctx.moveTo(progressX, 0);
        ctx.lineTo(progressX, height);
        ctx.stroke();
        ctx.shadowBlur = 0;

        ctx.fillStyle = '#fff';
        ctx.beginPath();
        ctx.arc(progressX, 8, 4, 0, Math.PI * 2);
        ctx.fill();
      }

      const hoverTime = hoverTimeRef.current;
      if (hoverTime !== null && dur > 0) {
        const hoverX = (hoverTime / dur) * width;
        ctx.strokeStyle = 'rgba(255, 255, 255, 0.45)';
        ctx.lineWidth = 1;
        ctx.setLineDash([2, 2]);
        ctx.beginPath();
        ctx.moveTo(hoverX, 0);
        ctx.lineTo(hoverX, height);
        ctx.stroke();
        ctx.setLineDash([]);
      }

      if (isPlayingRef.current) {
        animFrameRef.current = requestAnimationFrame(render);
      } else {
        animFrameRef.current = null;
      }
    };

    drawFrameRef.current = () => {
      if (animFrameRef.current != null) return;
      render();
    };

    render();

    const stage = canvas.parentElement;
    const resizeObserver = typeof ResizeObserver !== 'undefined' && stage
      ? new ResizeObserver(() => {
          waveformLayersRef.current = null;
          bgGradCache.grad = null;
          if (!isPlayingRef.current) drawFrameRef.current();
        })
      : null;
    if (resizeObserver && stage) resizeObserver.observe(stage);

    return () => {
      isRunning = false;
      if (animFrameRef.current) {
        cancelAnimationFrame(animFrameRef.current);
        animFrameRef.current = null;
      }
      resizeObserver?.disconnect();
    };
  }, [viewMode, isPlaying, trackInfo]);

  const handleOpenExternal = () => {
    const api = getAssetAPI();
    if (api?.openNative) {
      api.openNative(asset.path);
    } else if (api?.openExternal) {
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
    <div className="audio-player-unified" ref={containerRef}>
      {/* Top Header Bar: Format Badge & 4-View Switcher */}
      <div className="audio-player-header">
        <div className="audio-header-left">
          <div className="audio-format-pill">
            <Music size={12} className="text-blue-400" />
            <span className="audio-format-tag">
              {trackInfo?.formatName || ext.toUpperCase()}
            </span>
            {trackInfo?.bitsPerSample && (
              <span className="audio-bit-tag">{trackInfo.bitsPerSample}-bit</span>
            )}
          </div>
        </div>

        {/* View Mode Segmented Controls */}
        <div className="audio-view-mode-tabs" title="Switch Visualizer View">
          <button
            className={`audio-mode-tab-btn ${viewMode === 'waveform' ? 'active' : ''}`}
            onClick={() => updateViewMode('waveform')}
            title="Linear Waveform View"
          >
            <Activity size={12} />
            <span>Linear</span>
          </button>
          <button
            className={`audio-mode-tab-btn ${viewMode === 'waveform-log' ? 'active' : ''}`}
            onClick={() => updateViewMode('waveform-log')}
            title="Logarithmic Waveform View"
          >
            <Radio size={12} />
            <span>Log</span>
          </button>
          <button
            className={`audio-mode-tab-btn ${viewMode === 'waveform-db' ? 'active' : ''}`}
            onClick={() => updateViewMode('waveform-db')}
            title="Decibel Scale Waveform View (-60dB to 0dB)"
          >
            <BarChart2 size={12} />
            <span>dB</span>
          </button>
          <button
            className={`audio-mode-tab-btn ${viewMode === 'spectrogram' ? 'active' : ''}`}
            onClick={() => updateViewMode('spectrogram')}
            title="Full-Track STFT Spectrogram & Heatmap"
          >
            <Sparkles size={12} />
            <span>Spectrogram</span>
          </button>
        </div>
      </div>

      {/* Visualizer Canvas Area */}
      <div className="audio-visualizer-stage">
        {loading && (
          <div className="audio-stage-loading">
            <RotateCcw size={24} className="spin-anim text-blue-400" />
            <span>Decoding & analyzing audio stream...</span>
          </div>
        )}

        <canvas
          ref={canvasRef}
          className="audio-canvas-element"
          onClick={handleCanvasClick}
          onMouseMove={handleCanvasMouseMove}
          onMouseLeave={handleCanvasMouseLeave}
        />

        {/* Floating Time / dB Tooltip on Hover (DOM-updated, no React re-render) */}
        <div ref={tooltipRef} className="audio-hover-tooltip" style={{ display: 'none' }}>
          <span ref={tooltipTimeRef}>0:00</span>
          <span ref={tooltipDbRef} className="tooltip-db" style={{ display: 'none' }} />
        </div>
      </div>

      {/* Track Information & Scrolling Title */}
      <div className="audio-track-info-section">
        <div className="audio-title-marquee-wrap" ref={titleContainerRef}>
          {isTitleOverflowing ? (
            <div className="audio-marquee-track">
              <span className="audio-title-text" ref={titleTextRef}>{asset.name}</span>
              <span className="audio-title-separator">•</span>
              <span className="audio-title-text">{asset.name}</span>
              <span className="audio-title-separator">•</span>
            </div>
          ) : (
            <span className="audio-title-text static" ref={titleTextRef}>{asset.name}</span>
          )}
        </div>

        {/* Technical Audio Metadata Pills */}
        <div className="audio-meta-pills-row">
          {trackInfo && (
            <>
              <span className="meta-pill">
                {trackInfo.sampleRate >= 1000 
                  ? `${(trackInfo.sampleRate / 1000).toFixed(1)} kHz` 
                  : `${trackInfo.sampleRate} Hz`}
              </span>
              <span className="meta-pill">
                {trackInfo.channels === 1 ? 'Mono' : trackInfo.channels === 2 ? 'Stereo' : `${trackInfo.channels} Ch`}
              </span>
              <span className="meta-pill">
                {formatTime(trackInfo.duration)}
              </span>
            </>
          )}
        </div>
      </div>

      {/* Error state alert */}
      {error && (
        <div className="audio-error-banner">
          <AlertCircle size={18} className="text-red-400 shrink-0" />
          <div className="audio-error-text">
            <span>{error}</span>
          </div>
          <div className="flex gap-2">
            <button className="toolbar-btn text-xs" onClick={handleOpenExternal} title="Open in System Media Player">
              <ExternalLink size={12} />
              <span>External</span>
            </button>
            <button className="toolbar-btn text-xs" onClick={handleOpenInExplorer} title="Reveal in Folder">
              <FolderOpen size={12} />
              <span>Folder</span>
            </button>
          </div>
        </div>
      )}

      {/* Audio Playback Controls Deck */}
      <div className="audio-controls-deck">
        {/* Scrubber Progress Bar */}
        <div className="audio-scrubber-bar">
          <span className="audio-time-label" ref={timeLabelRef}>0:00</span>
          <div className="audio-slider-container">
            <input
              ref={sliderRef}
              type="range"
              min={0}
              max={duration || 100}
              step={0.05}
              defaultValue={0}
              onPointerDown={(e) => {
                isScrubbingRef.current = true;
                e.currentTarget.setPointerCapture(e.pointerId);
              }}
              onPointerUp={handleScrubEnd}
              onPointerCancel={handleScrubEnd}
              onChange={(e) => {
                handleScrubInput(parseFloat(e.target.value));
                if (!isScrubbingRef.current && isPlayingRef.current) {
                  startPlaybackAt(currentTimeRef.current);
                }
              }}
              className="audio-timeline-slider"
            />
          </div>
          <span className="audio-time-label dim" ref={remainingLabelRef}>-0:00</span>
        </div>

        {/* Buttons Control Row */}
        <div className="audio-buttons-deck-row">
          {/* Left Action Group: Loop & Speed */}
          <div className="audio-btn-group left">
            <button 
              className={`audio-icon-action-btn ${isLooping ? 'active' : ''}`}
              onClick={toggleLoop}
              title={isLooping ? 'Loop Enabled' : 'Loop Disabled'}
            >
              <Repeat size={14} />
            </button>

            {/* Playback Speed Switcher */}
            <button
              className="audio-speed-pill-btn"
              onClick={() => {
                const speeds = [0.5, 1, 1.25, 1.5, 2];
                const nextIdx = (speeds.indexOf(playbackRate) + 1) % speeds.length;
                updatePlaybackRate(speeds[nextIdx]);
              }}
              title="Click to Cycle Playback Speed"
            >
              <span>{playbackRate}x</span>
            </button>
          </div>

          {/* Center Playback Controls */}
          <div className="audio-btn-group center">
            <button 
              className="audio-icon-action-btn"
              onClick={() => handleSkip(-5)}
              title="Rewind 5s"
            >
              <Rewind size={15} />
            </button>

            <button 
              className={`audio-primary-play-btn ${isPlaying ? 'playing' : ''}`}
              onClick={togglePlay}
              title={isPlaying ? 'Pause' : 'Play'}
            >
              {isPlaying ? <Pause size={20} /> : <Play size={20} className="play-icon-offset" />}
            </button>

            <button 
              className="audio-icon-action-btn"
              onClick={() => handleSkip(5)}
              title="Forward 5s"
            >
              <FastForward size={15} />
            </button>
          </div>

          {/* Right Action Group: Longer Precision Volume & Mute */}
          <div className="audio-btn-group right">
            <div className="audio-volume-control-wrap">
              <button 
                className={`audio-icon-action-btn ${isMuted || volume === 0 ? 'muted' : ''}`}
                onClick={toggleMute}
                title={isMuted ? 'Unmute' : 'Mute'}
              >
                {isMuted || volume === 0 ? <VolumeX size={15} /> : <Volume2 size={15} />}
              </button>
              <input
                type="range"
                min={0}
                max={1}
                step={0.01}
                value={isMuted ? 0 : volume}
                onChange={(e) => updateVolume(parseFloat(e.target.value))}
                className="audio-volume-range-slider"
                title={`Volume: ${Math.round((isMuted ? 0 : volume) * 100)}%`}
              />
              <span className="audio-volume-pct-label">
                {Math.round((isMuted ? 0 : volume) * 100)}%
              </span>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
