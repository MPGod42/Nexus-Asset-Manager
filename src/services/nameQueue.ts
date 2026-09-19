import { AssetFilter } from '../domain/AssetFilter';
import { Asset } from '../types/asset';
import { NameFormatStyle } from '../utils/nameFormatter';
import { yieldToMainThread } from '../utils/yieldToMain';
import { generate3DNameSuggestions, preloadAIVisionModel } from './aiVisionService';
import { autoTagQueue } from './autoTagService';
import { jobLog } from './jobLog';
import { thumbnailQueue } from './thumbnailService';

export type NameJobUpdate = {
  assetId: string;
  suggestions?: string[];
  error?: string;
  status: 'queued' | 'running' | 'completed' | 'failed';
  generating: boolean;
  pending: number;
};

type NameJob = {
  id: string;
  name: string;
  extension: string;
  path: string;
  thumbnailUrl?: string;
  namingCase: NameFormatStyle;
  iteration: number;
  previous: string[];
};

type SourceBatch = {
  assets: Asset[];
  namingCase: NameFormatStyle;
  iteration: number;
  index: number;
};

const INTAKE_CHUNK = 200;
const EMPTY_PREVIOUS: string[] = [];
const UI_FLUSH_MS = 48;

class NameQueue {
  private queue: NameJob[] = [];
  private queuedIds = new Set<string>();
  private cancelledIds = new Set<string>();
  private currentJob: NameJob | null = null;
  private isProcessing = false;
  private stopped = false;
  private draining = false;
  private gpuHold = false;
  private sources: SourceBatch[] = [];
  private previous: Record<string, string[]> = {};
  private listeners = new Set<(update: NameJobUpdate) => void>();
  private pendingById = new Map<string, Omit<NameJobUpdate, 'generating' | 'pending'>>();
  private flushTimer: ReturnType<typeof setTimeout> | null = null;

  subscribe(listener: (update: NameJobUpdate) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  peekPending(limit: number): Array<{ id: string; name: string }> {
    const out: Array<{ id: string; name: string }> = [];
    for (const job of this.queue) {
      if (out.length >= limit) return out;
      out.push({ id: job.id, name: job.name });
    }
    for (const src of this.sources) {
      for (let i = src.index; i < src.assets.length; i++) {
        if (out.length >= limit) return out;
        const asset = src.assets[i];
        if (!asset?.id) continue;
        out.push({ id: asset.id, name: asset.name });
      }
    }
    return out;
  }

  hasPendingWork(): boolean {
    return this.sourceRemaining() > 0 || this.queue.length > 0 || this.isProcessing;
  }

  enqueueBatch(assets: Asset[], namingCase: NameFormatStyle, iteration = 0) {
    this.stopped = false;
    if (!assets || assets.length === 0) return;
    // Keep the caller's array by reference and convert in chunks on idle frames
    // so selecting thousands of models does not copy them on the click handler.
    this.sources.push({ assets, namingCase, iteration, index: 0 });
    this.emitStatus();
    this.drainIntake();
    preloadAIVisionModel().catch(() => {});
  }

  stop() {
    this.stopped = true;
    this.sources = [];
    this.queue = [];
    this.queuedIds.clear();
    this.pendingById.clear();
    if (this.currentJob) this.cancelledIds.add(this.currentJob.id);
    this.releaseGpuHold();
    this.emitStatus();
    this.flushListeners();
  }

  dropForFolder(folderPath: string, assetIds?: Set<string>) {
    if (!folderPath && (!assetIds || assetIds.size === 0)) return;
    const dropJob = (id: string, path?: string, dirPath?: string) =>
      Boolean(assetIds?.has(id)) ||
      (folderPath && path ? AssetFilter.isPathInsideFolder(path, folderPath) : false) ||
      (folderPath && dirPath ? AssetFilter.isPathInsideFolder(dirPath, folderPath) : false) ||
      !jobLog.isPathActive(path, dirPath);
    this.queue = this.queue.filter((job) => {
      if (!dropJob(job.id, job.path)) return true;
      this.queuedIds.delete(job.id);
      delete this.previous[job.id];
      this.pendingById.delete(job.id);
      return false;
    });
    this.sources = this.sources
      .map((src) => {
        let consumed = 0;
        const assets: Asset[] = [];
        for (let i = 0; i < src.assets.length; i++) {
          const asset = src.assets[i];
          if (dropJob(asset.id, asset.path, asset.dirPath)) {
            this.queuedIds.delete(asset.id);
            delete this.previous[asset.id];
            this.pendingById.delete(asset.id);
            continue;
          }
          if (i < src.index) consumed += 1;
          assets.push(asset);
        }
        return { ...src, assets, index: consumed };
      })
      .filter((src) => src.index < src.assets.length);
    if (this.currentJob && dropJob(this.currentJob.id, this.currentJob.path)) {
      this.cancelledIds.add(this.currentJob.id);
    }
    this.emitStatus();
  }

  dropAll() {
    this.sources = [];
    this.queue = [];
    this.queuedIds.clear();
    this.pendingById.clear();
    this.previous = {};
    if (this.currentJob) this.cancelledIds.add(this.currentJob.id);
    this.emitStatus();
  }

  private sourceRemaining(): number {
    let n = 0;
    for (const src of this.sources) n += Math.max(0, src.assets.length - src.index);
    return n;
  }

  private pendingCount(): number {
    return this.queue.length + this.sourceRemaining();
  }

  private acquireGpuHold() {
    if (this.gpuHold) return;
    this.gpuHold = true;
    autoTagQueue.setSuspended(true);
    thumbnailQueue.setPause3d(true, 'naming');
  }

  private releaseGpuHold() {
    if (!this.gpuHold) return;
    this.gpuHold = false;
    autoTagQueue.setSuspended(false);
    thumbnailQueue.setPause3d(false, 'naming');
  }

  private emit(update: Omit<NameJobUpdate, 'generating' | 'pending'>) {
    if (update.assetId) this.pendingById.set(update.assetId, update);
    this.scheduleFlush();
  }

  private emitStatus() {
    jobLog.setQueueDepth('naming', this.pendingCount());
    this.scheduleFlush();
  }

  private scheduleFlush() {
    if (this.flushTimer != null) return;
    this.flushTimer = setTimeout(() => {
      this.flushTimer = null;
      this.flushListeners();
    }, UI_FLUSH_MS);
  }

  private flushListeners() {
    if (this.flushTimer != null) {
      clearTimeout(this.flushTimer);
      this.flushTimer = null;
    }
    const generating = this.isProcessing || this.pendingCount() > 0;
    const pending = Math.max(0, this.pendingCount());
    const items = Array.from(this.pendingById.values());
    this.pendingById.clear();
    if (this.listeners.size === 0) return;
    if (items.length === 0) {
      const payload: NameJobUpdate = { assetId: '', status: 'queued', generating, pending };
      for (const listener of this.listeners) listener(payload);
      return;
    }
    for (const update of items) {
      const payload: NameJobUpdate = { ...update, generating, pending };
      for (const listener of this.listeners) listener(payload);
    }
  }

  private async drainIntake() {
    if (this.draining) return;
    this.draining = true;
    try {
      while (this.sources.length > 0 && !this.stopped) {
        const src = this.sources[0];
        const end = Math.min(src.index + INTAKE_CHUNK, src.assets.length);
        for (; src.index < end; src.index++) {
          const asset = src.assets[src.index];
          if (!asset?.id || !asset.name) continue;
          if (!jobLog.isPathActive(asset.path, asset.dirPath)) continue;
          if (this.queuedIds.has(asset.id)) continue;
          this.queuedIds.add(asset.id);
          this.queue.push({
            id: asset.id,
            name: asset.name,
            extension: asset.extension,
            path: asset.path,
            thumbnailUrl: asset.thumbnailUrl,
            namingCase: src.namingCase,
            iteration: src.iteration,
            previous: this.previous[asset.id] || EMPTY_PREVIOUS
          });
        }
        if (src.index >= src.assets.length) this.sources.shift();
        this.emitStatus();
        this.processNext();
        if (this.sources.length > 0) await yieldToMainThread();
      }
    } finally {
      this.draining = false;
      this.emitStatus();
      this.processNext();
    }
  }

  private async processNext() {
    if (this.isProcessing) return;
    if (this.stopped || this.queue.length === 0) return;
    this.isProcessing = true;
    this.acquireGpuHold();
    try {
      while (this.queue.length > 0 && !this.stopped) {
        await yieldToMainThread();
        if (this.stopped) break;
        const job = this.queue.shift()!;
        this.queuedIds.delete(job.id);
        this.currentJob = job;
        const jobId = jobLog.beginWork('naming', {
          key: job.id,
          label: job.name,
          path: job.path,
          folderPath: jobLog.folderForPath(job.path)
        });
        this.emitStatus();
        this.emit({ assetId: job.id, status: 'running' });
        try {
          if (this.cancelledIds.has(job.id)) {
            jobLog.dismissWork(jobId);
            this.emit({ assetId: job.id, status: 'failed', error: 'Folder unmounted' });
            continue;
          }
          const suggestions = await generate3DNameSuggestions(
            {
              id: job.id,
              name: job.name,
              extension: job.extension,
              path: job.path,
              thumbnailUrl: job.thumbnailUrl
            },
            job.namingCase,
            undefined,
            job.iteration,
            job.previous
          );
          if (this.stopped || this.cancelledIds.has(job.id)) {
            const message = this.stopped ? 'Generation stopped' : 'Folder unmounted';
            jobLog.dismissWork(jobId);
            this.emit({ assetId: job.id, status: 'failed', error: message });
            if (this.stopped) break;
            continue;
          }
          this.previous[job.id] = [...job.previous, ...suggestions];
          jobLog.finishWork(jobId, 'completed');
          this.emit({ assetId: job.id, status: 'completed', suggestions });
        } catch (err: any) {
          const message = err?.message || 'AI vision analysis failed';
          jobLog.finishWork(jobId, 'failed', this.stopped ? 'Generation stopped' : message);
          this.emit({
            assetId: job.id,
            status: 'failed',
            error: this.stopped ? 'Generation stopped' : message
          });
          if (this.stopped) break;
        } finally {
          this.cancelledIds.delete(job.id);
          this.currentJob = null;
          jobLog.dismissWork(jobId);
          this.emitStatus();
        }
      }
    } finally {
      this.isProcessing = false;
      if (this.stopped || (this.queue.length === 0 && this.sourceRemaining() === 0)) {
        this.releaseGpuHold();
      }
      this.emitStatus();
    }
    if (!this.stopped && this.queue.length > 0) this.processNext();
  }
}

export const nameQueue = new NameQueue();
