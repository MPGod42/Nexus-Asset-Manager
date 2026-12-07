/**
 * Audio decoder and analysis utility for Nexus Asset Manager.
 * Provides custom parsing for standard & non-standard WAV files (20-bit, 24-bit, 32-bit,
 * IEEE float, extensible chunks, unusual sample rates), full-track STFT spectrogram analysis,
 * and Web Audio API playback management.
 */

export interface TrackAnalysis {
  linearPeaks: number[];
  logPeaks: number[];
  dbPeaks: number[];
  spectrogram: Float32Array[]; // [timeSliceIndex][freqBinIndex]
}

export interface WavHeaderInfo {
  format: number;
  channels: number;
  sampleRate: number;
  byteRate: number;
  blockAlign: number;
  bitsPerSample: number;
  formatName: string;
  dataOffset: number;
  dataLength: number;
}

/**
 * Parses WAV file buffer headers and extracts PCM/Float sample data
 */
export function parseWav(buffer: ArrayBuffer): { header: WavHeaderInfo; channelData: Float32Array[] } | null {
  try {
    if (buffer.byteLength < 44) return null;
    const view = new DataView(buffer);

    // Check 'RIFF' and 'WAVE'
    const riff = String.fromCharCode(view.getUint8(0), view.getUint8(1), view.getUint8(2), view.getUint8(3));
    const wave = String.fromCharCode(view.getUint8(8), view.getUint8(9), view.getUint8(10), view.getUint8(11));
    if (riff !== 'RIFF' && riff !== 'RIFX') return null;
    if (wave !== 'WAVE') return null;

    const isLittleEndian = riff === 'RIFF';
    let offset = 12;
    let fmt: {
      format: number;
      channels: number;
      sampleRate: number;
      byteRate: number;
      blockAlign: number;
      bitsPerSample: number;
    } | null = null;
    let dataOffset = 0;
    let dataLength = 0;

    while (offset < buffer.byteLength - 8) {
      const chunkId = String.fromCharCode(
        view.getUint8(offset),
        view.getUint8(offset + 1),
        view.getUint8(offset + 2),
        view.getUint8(offset + 3)
      );
      const chunkSize = view.getUint32(offset + 4, isLittleEndian);

      if (chunkId === 'fmt ') {
        let format = view.getUint16(offset + 8, isLittleEndian);
        const channels = view.getUint16(offset + 10, isLittleEndian);
        const sampleRate = view.getUint32(offset + 12, isLittleEndian);
        const byteRate = view.getUint32(offset + 16, isLittleEndian);
        const blockAlign = view.getUint16(offset + 20, isLittleEndian);
        const bitsPerSample = view.getUint16(offset + 22, isLittleEndian);

        // Handle WAVE_FORMAT_EXTENSIBLE (0xFFFE)
        if (format === 0xfffe && chunkSize >= 40) {
          const subFormat = view.getUint16(offset + 32, isLittleEndian);
          if (subFormat === 1) format = 1; // PCM
          else if (subFormat === 3) format = 3; // IEEE Float
        }

        fmt = {
          format,
          channels,
          sampleRate,
          byteRate,
          blockAlign: blockAlign || Math.ceil((channels * bitsPerSample) / 8),
          bitsPerSample
        };
      } else if (chunkId === 'data') {
        dataOffset = offset + 8;
        dataLength = Math.min(chunkSize, buffer.byteLength - dataOffset);
      }

      offset += 8 + chunkSize;
      if (chunkSize % 2 !== 0) offset++; // Chunk padding alignment
    }

    if (!fmt || !dataOffset || dataLength <= 0) return null;

    let formatName = 'PCM';
    if (fmt.format === 3) formatName = 'IEEE Float';
    else if (fmt.format === 6) formatName = 'A-law';
    else if (fmt.format === 7) formatName = 'μ-law';

    const header: WavHeaderInfo = {
      ...fmt,
      formatName,
      dataOffset,
      dataLength
    };

    const numChannels = Math.max(1, fmt.channels);
    const bitsPerSample = fmt.bitsPerSample || 16;
    const bytesPerSample = Math.ceil(bitsPerSample / 8);
    const blockAlign = fmt.blockAlign || bytesPerSample * numChannels;
    const totalFrames = Math.floor(dataLength / blockAlign);

    if (totalFrames <= 0) return null;

    const channelData: Float32Array[] = Array.from({ length: numChannels }, () => new Float32Array(totalFrames));
    let readPos = dataOffset;

    for (let i = 0; i < totalFrames; i++) {
      for (let ch = 0; ch < numChannels; ch++) {
        let sample = 0;
        if (readPos + bytesPerSample <= buffer.byteLength) {
          if (bitsPerSample === 8) {
            sample = (view.getUint8(readPos) - 128) / 128.0;
            readPos += 1;
          } else if (bitsPerSample === 16) {
            sample = view.getInt16(readPos, isLittleEndian) / 32768.0;
            readPos += 2;
          } else if (bitsPerSample === 20 || bitsPerSample === 24) {
            if (bytesPerSample === 3) {
              const b0 = view.getUint8(readPos);
              const b1 = view.getUint8(readPos + 1);
              const b2 = view.getUint8(readPos + 2);
              let val = isLittleEndian ? (b0 | (b1 << 8) | (b2 << 16)) : ((b0 << 16) | (b1 << 8) | b2);
              if (val & 0x800000) val -= 0x1000000;
              sample = val / 8388608.0;
              readPos += 3;
            } else {
              readPos += bytesPerSample;
            }
          } else if (bitsPerSample === 32) {
            if (fmt.format === 3) {
              sample = view.getFloat32(readPos, isLittleEndian);
            } else {
              sample = view.getInt32(readPos, isLittleEndian) / 2147483648.0;
            }
            readPos += 4;
          } else if (bitsPerSample === 64 && fmt.format === 3) {
            sample = view.getFloat64(readPos, isLittleEndian);
            readPos += 8;
          } else {
            readPos += bytesPerSample;
          }
        }

        channelData[ch][i] = Math.max(-1, Math.min(1, isNaN(sample) ? 0 : sample));
      }
    }

    return { header, channelData };
  } catch (err) {
    console.warn('Custom WAV parser error:', err);
    return null;
  }
}

/**
 * Computes linear, logarithmic, and dB peak envelopes across the track
 */
export function computePeaks(channelData: Float32Array[], points: number = 240): {
  linearPeaks: number[];
  logPeaks: number[];
  dbPeaks: number[];
} {
  if (!channelData || channelData.length === 0 || channelData[0].length === 0) {
    return {
      linearPeaks: new Array(points).fill(0.1),
      logPeaks: new Array(points).fill(0.1),
      dbPeaks: new Array(points).fill(0.1)
    };
  }

  const length = channelData[0].length;
  const numChannels = channelData.length;
  const blockSize = Math.max(1, Math.floor(length / points));
  const linearPeaks: number[] = [];
  const logPeaks: number[] = [];
  const dbPeaks: number[] = [];

  for (let i = 0; i < points; i++) {
    const start = i * blockSize;
    const end = Math.min(length, start + blockSize);
    let maxAmp = 0;

    for (let c = 0; c < numChannels; c++) {
      const ch = channelData[c];
      for (let j = start; j < end; j++) {
        const abs = Math.abs(ch[j]);
        if (abs > maxAmp) maxAmp = abs;
      }
    }

    linearPeaks.push(maxAmp);

    // Logarithmic amplitude envelope (power 0.42 to expand low levels without flattening transients)
    const logAmp = Math.pow(Math.max(0, maxAmp), 0.42);
    logPeaks.push(logAmp);

    // Decibel scale: map -60dB (floor) to 0, 0dB to 1
    const clampedAmp = Math.max(0.0009765625, maxAmp); // ~ -60dB floor
    const db = 20 * Math.log10(clampedAmp);
    const normalizedDb = Math.max(0, Math.min(1, (db + 60) / 60));
    dbPeaks.push(normalizedDb);
  }

  return { linearPeaks, logPeaks, dbPeaks };
}

/**
 * Computes a full-track 2D STFT Spectrogram matrix (time slices x frequency bins)
 */
export function computeTrackSpectrogram(
  channelData: Float32Array[],
  sampleRate: number,
  numSlices: number = 220,
  numBins: number = 48
): Float32Array[] {
  if (!channelData || channelData.length === 0 || channelData[0].length === 0) {
    return [];
  }

  // Use mono or left channel for spectrogram
  const mono = channelData[0];
  const totalSamples = mono.length;
  const sliceStep = Math.max(1, Math.floor(totalSamples / numSlices));
  const windowSize = 256;
  const spectrogram: Float32Array[] = [];

  // Precompute Hanning window
  const hanning = new Float32Array(windowSize);
  for (let i = 0; i < windowSize; i++) {
    hanning[i] = 0.5 * (1 - Math.cos((2 * Math.PI * i) / (windowSize - 1)));
  }

  // Precompute frequencies across logarithmic audible spectrum (45 Hz to 18 kHz)
  const minFreq = 45;
  const maxFreq = Math.min(18000, sampleRate / 2);
  const freqs = new Float32Array(numBins);
  for (let k = 0; k < numBins; k++) {
    freqs[k] = minFreq * Math.pow(maxFreq / minFreq, k / (numBins - 1));
  }

  for (let s = 0; s < numSlices; s++) {
    const start = s * sliceStep;
    const bins = new Float32Array(numBins);

    for (let k = 0; k < numBins; k++) {
      const omega = (2 * Math.PI * freqs[k]) / sampleRate;
      let real = 0;
      let imag = 0;

      // Downsample window step for blazing fast calculation
      const step = 2;
      for (let n = 0; n < windowSize; n += step) {
        const sampleIdx = start + n;
        const sample = sampleIdx < totalSamples ? mono[sampleIdx] * hanning[n] : 0;
        real += sample * Math.cos(omega * n);
        imag -= sample * Math.sin(omega * n);
      }

      const mag = Math.sqrt(real * real + imag * imag) / (windowSize / (4 * step));
      // Log magnitude compression for vibrant color distribution
      const db = 20 * Math.log10(Math.max(0.0005, mag));
      bins[k] = Math.max(0, Math.min(1, (db + 55) / 55));
    }

    spectrogram.push(bins);
  }

  return spectrogram;
}

/**
 * Creates an AudioBuffer from channel Float32Array data in an AudioContext
 */
export function createAudioBuffer(
  audioCtx: AudioContext,
  channelData: Float32Array[],
  sampleRate: number
): AudioBuffer {
  const targetSampleRate = audioCtx.sampleRate;
  const numChannels = channelData.length;
  const sourceLength = channelData[0].length;

  if (sampleRate < 8000 || sampleRate !== targetSampleRate) {
    const ratio = targetSampleRate / sampleRate;
    const targetLength = Math.max(1, Math.round(sourceLength * ratio));
    const audioBuffer = audioCtx.createBuffer(numChannels, targetLength, targetSampleRate);

    for (let c = 0; c < numChannels; c++) {
      const src = channelData[c];
      const dst = audioBuffer.getChannelData(c);
      for (let i = 0; i < targetLength; i++) {
        const srcPos = i / ratio;
        const index = Math.floor(srcPos);
        const frac = srcPos - index;
        const s0 = src[index] || 0;
        const s1 = src[Math.min(sourceLength - 1, index + 1)] || 0;
        dst[i] = s0 + (s1 - s0) * frac;
      }
    }
    return audioBuffer;
  } else {
    const audioBuffer = audioCtx.createBuffer(numChannels, sourceLength, sampleRate);
    for (let c = 0; c < numChannels; c++) {
      audioBuffer.getChannelData(c).set(channelData[c]);
    }
    return audioBuffer;
  }
}

/**
 * Encodes Float32 channel data into standard 16-bit PCM WAV Blob
 */
export function encode16BitWavBlob(channelData: Float32Array[], sampleRate: number): Blob {
  const numChannels = channelData.length;
  const numFrames = channelData[0].length;
  const bytesPerSample = 2;
  const blockAlign = numChannels * bytesPerSample;
  const byteRate = Math.round(sampleRate * blockAlign);
  const dataSize = numFrames * blockAlign;
  const buffer = new ArrayBuffer(44 + dataSize);
  const view = new DataView(buffer);

  // RIFF Chunk
  writeString(view, 0, 'RIFF');
  view.setUint32(4, 36 + dataSize, true);
  writeString(view, 8, 'WAVE');

  // fmt Chunk
  writeString(view, 12, 'fmt ');
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, numChannels, true);
  view.setUint32(24, Math.round(sampleRate), true);
  view.setUint32(28, byteRate, true);
  view.setUint16(32, blockAlign, true);
  view.setUint16(34, 16, true); // 16-bit

  // data Chunk
  writeString(view, 36, 'data');
  view.setUint32(40, dataSize, true);

  let offset = 44;
  for (let i = 0; i < numFrames; i++) {
    for (let c = 0; c < numChannels; c++) {
      const sample = Math.max(-1, Math.min(1, channelData[c][i]));
      const int16 = sample < 0 ? sample * 32768 : sample * 32767;
      view.setInt16(offset, Math.round(int16), true);
      offset += 2;
    }
  }

  return new Blob([buffer], { type: 'audio/wav' });
}

function writeString(view: DataView, offset: number, string: string) {
  for (let i = 0; i < string.length; i++) {
    view.setUint8(offset + i, string.charCodeAt(i));
  }
}

function analyzeOnThisThread(
  channelData: Float32Array[],
  sampleRate: number,
  peakPoints: number,
  specSlices: number,
  specBins: number
): TrackAnalysis {
  const peaks = computePeaks(channelData, peakPoints);
  return {
    ...peaks,
    spectrogram: computeTrackSpectrogram(channelData, sampleRate, specSlices, specBins)
  };
}

/**
 * Run peak/STFT analysis off the UI thread. Falls back to sync compute if workers
 * are unavailable. Call `cancel()` when the selected asset changes.
 */
export function analyzeTrackOffthread(
  channelData: Float32Array[],
  sampleRate: number,
  options?: { peakPoints?: number; specSlices?: number; specBins?: number }
): { promise: Promise<TrackAnalysis>; cancel: () => void } {
  const peakPoints = options?.peakPoints ?? 280;
  const specSlices = options?.specSlices ?? 240;
  const specBins = options?.specBins ?? 56;
  let cancelled = false;
  let worker: Worker | null = null;

  const promise = new Promise<TrackAnalysis>((resolve) => {
    const finish = (result: TrackAnalysis) => {
      if (!cancelled) resolve(result);
    };
    try {
      worker = new Worker(new URL('../workers/audioAnalyze.worker.ts', import.meta.url), {
        type: 'module'
      });
    } catch {
      finish(analyzeOnThisThread(channelData, sampleRate, peakPoints, specSlices, specBins));
      return;
    }
    worker.onmessage = (event: MessageEvent<TrackAnalysis>) => {
      worker?.terminate();
      worker = null;
      finish(event.data);
    };
    worker.onerror = () => {
      worker?.terminate();
      worker = null;
      finish(analyzeOnThisThread(channelData, sampleRate, peakPoints, specSlices, specBins));
    };
    const channels = channelData.map((ch) => {
      const copy = new Float32Array(ch.length);
      copy.set(ch);
      return copy;
    });
    const transferables = channels.map((ch) => ch.buffer);
    worker.postMessage({ channels, sampleRate, peakPoints, specSlices, specBins }, transferables);
  });

  return {
    promise,
    cancel: () => {
      cancelled = true;
      worker?.terminate();
      worker = null;
    }
  };
}
