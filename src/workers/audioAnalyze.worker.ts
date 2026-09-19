import { computePeaks, computeTrackSpectrogram } from '../utils/audioDecoder';

interface AnalyzeRequest {
  channels: Float32Array[];
  sampleRate: number;
  peakPoints: number;
  specSlices: number;
  specBins: number;
}

self.onmessage = (event: MessageEvent<AnalyzeRequest>) => {
  const { channels, sampleRate, peakPoints, specSlices, specBins } = event.data;
  const peaks = computePeaks(channels, peakPoints);
  const spectrogram = computeTrackSpectrogram(channels, sampleRate, specSlices, specBins);
  postMessage({ ...peaks, spectrogram });
};
