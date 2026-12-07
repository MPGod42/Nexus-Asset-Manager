import { AssetFilter } from '../domain/AssetFilter';
import { Asset } from '../types/asset';
import { getAssetAPI } from '../lib/assetApi';
import { loadLocalAISettings, LocalAISettings } from './settingsService';
import { assetUrlToPath } from '../utils/assetUrl';
import { yieldToMainThread } from '../utils/yieldToMain';
import { jobLog } from './jobLog';

// Only categories where a rendered thumbnail is actually a photo/render of the asset
// itself (not a waveform or icon) are worth sending to a vision model for tagging.
// Exported so UI (the "Regenerate Tags" context menu entry) can gate on the same rule
// rather than duplicating it and risking drift.
export const AUTO_TAG_SUPPORTED_CATEGORIES = new Set(['3d', 'image', 'video']);

const TAG_TIMEOUT_MS = 60_000;

/** True when this asset should be background-tagged after a restart or scan.
 * Tags themselves live in SQLite (`assets.tags` + `metadata.custom.autoTagAttempted`);
 * the in-memory queue is rebuilt from that on launch. Audio is excluded because a
 * waveform thumbnail is not a picture of the sound. */
export function assetNeedsAutoTag(
  asset: Pick<Asset, 'category' | 'tags' | 'thumbnailUrl' | 'thumbnailStatus' | 'metadata'>
): boolean {
  if (!AUTO_TAG_SUPPORTED_CATEGORIES.has(asset.category)) return false;
  if (asset.metadata?.custom?.autoTagAttempted) return false;
  if (asset.tags && asset.tags.length > 0) return false;
  if (!assetHasTagSource(asset)) return false;
  return true;
}

/** Anything the vision model can look at — a ready status is nice but a URL is enough. */
export function assetHasTagSource(
  asset: Pick<Asset, 'thumbnailUrl' | 'thumbnailStatus'>,
  imageHint?: string
): boolean {
  if (imageHint) return true;
  return Boolean(asset.thumbnailUrl);
}

function normalizeTags(raw: string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const t of raw) {
    const clean = String(t)
      .toLowerCase()
      .trim()
      .replace(/[^a-z0-9_\- ]/g, '')
      .trim()
      .replace(/\s+/g, '_');
    if (!clean || clean.length > 30 || seen.has(clean)) continue;
    seen.add(clean);
    out.push(clean);
  }
  return out.slice(0, 6);
}

/**
 * Automatic background tagging. Two ways an asset enters the queue:
 *  1. A thumbnail was just rendered for it (thumbnailService.ts calls `enqueue` with
 *     that same image — no extra rendering cost).
 *  2. It already had a thumbnail from a previous session (the common case for an
 *     existing library — nothing re-renders an already-cached thumbnail, so this queue
 *     would otherwise never see those assets at all). `enqueueBatch` is called
 *     whenever the asset list changes; for anything with a ready thumbnail but no
 *     image handed to it directly, the cached thumbnail is fetched and converted to a
 *     data URL lazily, right before that item is actually processed (not for the whole
 *     batch up front — with a large library that would mean thousands of concurrent
 *     fetches at once).
 *
 * Purely additive — never overwrites existing tags, never renames or otherwise
 * modifies the file. Automatic tagging only runs while Local AI is enabled, and
 * existing-library tagging is opt-in (Settings asks when AI is turned on).
 *
 * Every asset is attempted at most once (tracked via `metadata.custom.autoTagAttempted`,
 * persisted to the DB), so re-scans and app restarts don't repeatedly retry assets that
 * already got a (possibly empty) result.
 */
const INTAKE_CHUNK = 250;

class AutoTagQueue {
  private queue: Array<{ asset: Asset; imageDataUrl?: string; force?: boolean }> = [];
  private intake: Asset[] = [];
  private waitingForThumb = new Map<string, Asset>();
  private queuedIds = new Set<string>();
  private isProcessing = false;
  private drainingIntake = false;
  private inFlight = new Set<string>();
  private inFlightAssets = new Map<string, Asset>();
  private cancelledIds = new Set<string>();
  private seen = new Set<string>();
  /** In-memory only — used while the enable-AI prompt is open, and while the
   * naming modal is running inference, so tagging doesn't fight the same model. */
  private suspended = false;
  /** True when tagging stalled because the configured Local AI model isn't downloaded yet. */
  private waitingForModel = false;

  /**
   * User-triggered re-tag — "Regenerate Tags" in the context menu, or "Regenerate All
   * Tags" in Settings. Unlike enqueue(), this bypasses every "don't bother, it's
   * already tagged/attempted" guard (that's the whole point of an explicit regenerate)
   * and jumps to the front of the queue rather than waiting behind background work.
   * The result REPLACES existing tags instead of merging with them (see tagOne) — a
   * deliberate re-tag should reflect the model's current answer, not accumulate stale
   * ones from a previous run.
   */
  public regenerateTags(asset: Asset, imageDataUrl?: string) {
    this.regenerateTagsBatch([asset], imageDataUrl);
  }

  public regenerateTagsBatch(assets: Asset[], imageDataUrl?: string) {
    const incoming: Array<{ asset: Asset; imageDataUrl?: string; force: true }> = [];
    const drop = new Set<string>();
    for (const asset of assets) {
      if (!AUTO_TAG_SUPPORTED_CATEGORIES.has(asset.category)) continue;
      if (this.inFlight.has(asset.id)) continue;
      drop.add(asset.id);
      this.seen.add(asset.id);
      this.queuedIds.add(asset.id);
      incoming.push({ asset, imageDataUrl, force: true });
    }
    if (incoming.length === 0) return;
    if (drop.size > 0) {
      this.queue = this.queue.filter((item) => !drop.has(item.asset.id));
    }
    this.queue = [...incoming, ...this.queue];
    this.emitStatus();
    this.processNext();
  }

  public enqueue(asset: Asset, imageDataUrl?: string) {
    if (!this.pushOne(asset, imageDataUrl, false)) return;
    this.emitStatus();
    this.processNext();
  }

  public enqueueBatch(assets: Asset[]) {
    const live = assets.filter((asset) => jobLog.isPathActive(asset.path, asset.dirPath));
    if (live.length === 0) return;
    if (live.length === 1) {
      this.enqueue(live[0]);
      return;
    }
    this.intake.push(...live);
    this.emitStatus();
    this.drainIntake();
  }

  /**
   * User clicked "Generate tags" for the existing library. Unlike the silent
   * background sweep, every untagged image/3d/video is counted as a job immediately.
   * Assets that still need a thumbnail sit in waiting-for-thumb until one exists.
   */
  public enqueueExistingLibrary(assets: Asset[]) {
    let added = 0;
    for (const asset of assets) {
      if (!jobLog.isPathActive(asset.path, asset.dirPath)) continue;
      if (!AUTO_TAG_SUPPORTED_CATEGORIES.has(asset.category)) continue;
      if (this.inFlight.has(asset.id) || this.queuedIds.has(asset.id)) continue;
      if (asset.metadata?.custom?.autoTagAttempted) continue;
      if (asset.tags && asset.tags.length > 0) {
        this.markAttempted(asset);
        continue;
      }
      this.queuedIds.add(asset.id);
      if (assetHasTagSource(asset)) {
        this.seen.add(asset.id);
        this.queue.push({ asset });
      } else {
        this.waitingForThumb.set(asset.id, asset);
      }
      added += 1;
    }
    this.emitStatus();
    if (added > 0) this.processNext();
  }

  private pushOne(
    asset: Asset,
    imageDataUrl: string | undefined,
    silent: boolean,
    enabled = loadLocalAISettings().enabled
  ): boolean {
    if (!jobLog.isPathActive(asset.path, asset.dirPath)) return false;
    if (!AUTO_TAG_SUPPORTED_CATEGORIES.has(asset.category)) return false;
    if (!enabled) return false;
    if (this.inFlight.has(asset.id)) return false;
    if (asset.metadata?.custom?.autoTagAttempted) return false;
    if (asset.tags && asset.tags.length > 0) {
      this.markAttempted(asset);
      return false;
    }

    if (this.waitingForThumb.has(asset.id) && assetHasTagSource(asset, imageDataUrl)) {
      this.waitingForThumb.delete(asset.id);
      this.seen.add(asset.id);
      this.queue.push({ asset, imageDataUrl });
      if (!silent) {
        this.emitStatus();
        this.processNext();
      }
      return true;
    }

    if (this.seen.has(asset.id) || this.queuedIds.has(asset.id)) return false;
    if (!assetHasTagSource(asset, imageDataUrl)) return false;

    this.seen.add(asset.id);
    this.queuedIds.add(asset.id);
    this.queue.push({ asset, imageDataUrl });
    if (!silent) {
      this.emitStatus();
      this.processNext();
    }
    return true;
  }

  private async drainIntake() {
    if (this.drainingIntake) return;
    this.drainingIntake = true;
    try {
      while (this.intake.length > 0) {
        const enabled = loadLocalAISettings().enabled;
        if (!enabled) {
          this.intake = [];
          break;
        }
        const chunk = this.intake.splice(0, INTAKE_CHUNK);
        for (const asset of chunk) {
          this.pushOne(asset, undefined, true, enabled);
        }
        this.emitStatus();
        this.processNext();
        if (this.intake.length > 0) await yieldToMainThread();
      }
    } finally {
      this.drainingIntake = false;
      this.emitStatus();
      this.processNext();
    }
  }

  /** First N waiting names — for the jobs modal. Does not copy the full queue. */
  public peekPending(limit: number): Array<{ id: string; name: string }> {
    const out: Array<{ id: string; name: string }> = [];
    for (const item of this.queue) {
      if (out.length >= limit) return out;
      out.push({ id: item.asset.id, name: item.asset.name });
    }
    for (const asset of this.intake) {
      if (out.length >= limit) return out;
      out.push({ id: asset.id, name: asset.name });
    }
    for (const asset of this.waitingForThumb.values()) {
      if (out.length >= limit) return out;
      out.push({ id: asset.id, name: asset.name });
    }
    return out;
  }

  /** Drop an asset from waitingForThumb if thumbnailing failed or produced only
   * a placeholder icon so it never stalls the auto-tag counter forever. */
  public notifyThumbnailUnavailable(assetId: string) {
    if (!this.waitingForThumb.delete(assetId)) return;
    this.queuedIds.delete(assetId);
    this.seen.add(assetId);
    this.emitStatus();
  }

  /** StatusBar used to listen to this event; the jobs log now owns that UI. */
  private emitStatus() {
    const pending = this.queue.length + this.intake.length + this.waitingForThumb.size;
    jobLog.setQueueDepth('tags', pending, this.inFlight.size);
    const waiting = this.waitingForThumb.size;
    const settings = loadLocalAISettings();
    let hold: string | null = null;
    if (pending > 0) {
      if (this.suspended) {
        hold = 'Auto-tagging paused while name generation or AI setup is active';
      } else if (this.waitingForModel) {
        hold = 'Waiting for the Local AI model to finish downloading';
      } else if (settings.autoTagPaused && !this.queue.some((item) => item.force === true)) {
        hold = 'Automatic tagging is paused in Settings';
      } else if (waiting > 0) {
        hold = `${waiting.toLocaleString()} waiting for a thumbnail before tagging`;
      }
    }
    jobLog.setHold('tags', hold);
    if (typeof window !== 'undefined') {
      window.dispatchEvent(
        new CustomEvent('autotag-status', {
          detail: { pending, active: this.inFlight.size }
        })
      );
    }
  }

  private async processNext() {
    if (this.isProcessing) return;
    if (this.queue.length === 0) return;
    this.isProcessing = true;
    let waitForWake = false;
    try {
      while (this.queue.length > 0) {
        // Re-read settings every iteration so a pause/disable mid-run takes effect
        // immediately instead of only before the next enqueue. autoTagPaused only stops
        // the automatic background sweep — an explicit "Regenerate Tags" action (queued
        // at the front via regenerateTags/regenerateTagsBatch, force: true) still runs,
        // same as clicking "Regenerate Thumbnail" isn't blocked by a paused auto-tag queue.
        const settings = loadLocalAISettings();
        const isForced = this.queue[0].force === true;
        if (!settings.enabled || this.suspended || (!isForced && settings.autoTagPaused)) {
          waitForWake = true;
          break;
        }

        const item = this.queue[0];
        if (!jobLog.isPathActive(item.asset.path, item.asset.dirPath)) {
          this.queue.shift();
          this.queuedIds.delete(item.asset.id);
          this.waitingForThumb.delete(item.asset.id);
          this.emitStatus();
          continue;
        }
        if (!item.force && !assetHasTagSource(item.asset, item.imageDataUrl)) {
          this.queue.shift();
          this.waitingForThumb.set(item.asset.id, item.asset);
          this.emitStatus();
          continue;
        }
        this.inFlight.add(item.asset.id);
        this.inFlightAssets.set(item.asset.id, item.asset);
        const jobId = jobLog.beginWork('tags', {
          key: item.asset.id,
          label: item.asset.name,
          path: item.asset.path,
          folderPath: jobLog.folderForPath(item.asset.path)
        });
        this.emitStatus();
        try {
          if (this.cancelledIds.has(item.asset.id)) {
            this.queue.shift();
            this.queuedIds.delete(item.asset.id);
            continue;
          }
          const outcome = await this.tagOne(item.asset, item.imageDataUrl, settings, item.force);
          if (this.cancelledIds.has(item.asset.id)) {
            this.queue.shift();
            this.queuedIds.delete(item.asset.id);
            continue;
          }
          if (outcome === 'not_ready') {
            // Model isn't on disk yet — leave the item queued and wait for a wake()
            // after download completes, instead of burning the one-shot attempted flag.
            this.waitingForModel = true;
            jobLog.dismissWork(jobId);
            this.inFlight.delete(item.asset.id);
            this.inFlightAssets.delete(item.asset.id);
            this.emitStatus();
            waitForWake = true;
            break;
          }
          this.waitingForModel = false;
          this.queue.shift();
          this.queuedIds.delete(item.asset.id);
          jobLog.finishWork(jobId, 'completed');
        } catch (err) {
          if (this.cancelledIds.has(item.asset.id)) {
            this.queue.shift();
            this.queuedIds.delete(item.asset.id);
            continue;
          }
          this.queue.shift();
          this.queuedIds.delete(item.asset.id);
          this.markAttempted(item.asset);
          jobLog.finishWork(jobId, 'failed', err instanceof Error ? err.message : 'Tag failed');
        } finally {
          this.cancelledIds.delete(item.asset.id);
          jobLog.dismissWork(jobId);
          this.inFlight.delete(item.asset.id);
          this.inFlightAssets.delete(item.asset.id);
          this.emitStatus();
        }
        await new Promise((resolve) => setTimeout(resolve, 150));
      }
    } finally {
      this.isProcessing = false;
    }
    if (!waitForWake && this.queue.length > 0) {
      this.processNext();
    }
  }

  /** Resume a queue that stalled because auto-tag was paused/disabled/suspended. */
  public wake() {
    this.waitingForModel = false;
    this.emitStatus();
    this.processNext();
  }

  public setSuspended(suspended: boolean) {
    this.suspended = suspended;
    this.emitStatus();
    if (!suspended) this.processNext();
  }

  public dropForFolder(folderPath: string, assetIds?: Set<string>) {
    if (!folderPath && (!assetIds || assetIds.size === 0)) return;
    const dropAsset = (asset: Asset) => {
      const hit =
        Boolean(assetIds?.has(asset.id)) ||
        (folderPath ? AssetFilter.assetBelongsToFolder(asset, folderPath) : false) ||
        !jobLog.isPathActive(asset.path, asset.dirPath);
      if (!hit) return false;
      this.queuedIds.delete(asset.id);
      this.seen.delete(asset.id);
      this.waitingForThumb.delete(asset.id);
      return true;
    };
    this.intake = this.intake.filter((asset) => !dropAsset(asset));
    this.queue = this.queue.filter((item) => !dropAsset(item.asset));
    for (const [id, asset] of [...this.waitingForThumb]) {
      if (dropAsset(asset)) this.waitingForThumb.delete(id);
    }
    for (const [id, asset] of this.inFlightAssets) {
      if (
        assetIds?.has(id) ||
        (folderPath && AssetFilter.assetBelongsToFolder(asset, folderPath)) ||
        !jobLog.isPathActive(asset.path, asset.dirPath)
      ) {
        this.cancelledIds.add(id);
      }
    }
    this.emitStatus();
  }

  public dropAll() {
    this.intake = [];
    this.queue = [];
    this.waitingForThumb.clear();
    this.queuedIds.clear();
    this.seen.clear();
    for (const id of this.inFlight) this.cancelledIds.add(id);
    this.emitStatus();
  }

  /** Drop automatic (non-forced) work when Local AI is turned off. */
  public clearAutomaticQueue() {
    this.intake = [];
    for (const id of this.waitingForThumb.keys()) this.queuedIds.delete(id);
    this.waitingForThumb.clear();
    this.queue = this.queue.filter((item) => {
      if (item.force === true) return true;
      this.queuedIds.delete(item.asset.id);
      return false;
    });
    this.emitStatus();
  }

  /** Persist "don't auto-tag these" so declining the enable prompt is sticky. */
  public skipExisting(assets: Asset[]) {
    const skip = new Set(assets.map((a) => a.id));
    this.intake = this.intake.filter((a) => !skip.has(a.id));
    for (const id of skip) {
      if (this.waitingForThumb.delete(id)) this.queuedIds.delete(id);
    }
    this.queue = this.queue.filter((item) => {
      if (item.force === true || !skip.has(item.asset.id)) return true;
      this.queuedIds.delete(item.asset.id);
      return false;
    });
    for (const asset of assets) {
      if (!AUTO_TAG_SUPPORTED_CATEGORIES.has(asset.category)) continue;
      this.seen.add(asset.id);
      const custom = { ...(asset.metadata?.custom || {}), autoTagAttempted: true };
      asset.metadata = { ...(asset.metadata || {}), custom };
    }
    this.emitStatus();
    this.persistAttempted(assets);
  }

  private async persistAttempted(assets: Asset[]) {
    const api = getAssetAPI();
    if (!api?.saveAssetMetadata) return;
    const CHUNK = 20;
    for (let i = 0; i < assets.length; i += CHUNK) {
      const slice = assets.slice(i, i + CHUNK);
      for (const asset of slice) {
        if (!AUTO_TAG_SUPPORTED_CATEGORIES.has(asset.category)) continue;
        api.saveAssetMetadata(asset.id, { metadata: { custom: asset.metadata?.custom } }).catch(() => {});
      }
      await yieldToMainThread();
    }
  }

  /** True while there is work queued or in flight — surfaced in Settings so the
   * "why isn't anything happening" question has a concrete answer. */
  public hasPendingWork(): boolean {
    return this.queue.length > 0 || this.intake.length > 0 || this.waitingForThumb.size > 0 || this.inFlight.size > 0;
  }

  private async tagOne(
    asset: Asset,
    imageHint: string | undefined,
    settings: LocalAISettings,
    force?: boolean
  ): Promise<'ok' | 'not_ready'> {
    const api = getAssetAPI();
    if (!api?.aiInferVision) {
      this.markAttempted(asset);
      return 'ok';
    }

    // Never trigger a model download from a silent background feature — only tag if
    // the model the user already configured is actually present on disk.
    const status = await api.aiGetModelStatus?.(settings.model).catch(() => null);
    if (!status || status.status !== 'downloaded') {
      return 'not_ready';
    }

    const imagePaths = collectTagImagePaths(asset, imageHint);
    if (imagePaths.length === 0 && !asset.thumbnailUrl) {
      this.markAttempted(asset);
      return 'ok';
    }

    const res = await Promise.race([
      api.aiInferVision({
        images: [],
        imagePaths,
        assetId: asset.id,
        assetInfo: { name: asset.name, extension: asset.extension, path: asset.path },
        model: settings.model,
        device: settings.executionDevice,
        mode: 'tags'
      }),
      new Promise<never>((_, reject) => {
        setTimeout(() => reject(new Error('timed out')), TAG_TIMEOUT_MS);
      })
    ]);

    const cleanTags = normalizeTags(Array.isArray(res?.suggestions) ? res.suggestions : []);

    if (this.cancelledIds.has(asset.id)) return 'ok';

    if (cleanTags.length > 0) {
      // Background auto-tag only ever adds to a (previously empty) tag list. An
      // explicit regenerate REPLACES it — the user asked for a fresh answer, not for
      // the old one accumulated alongside it.
      const finalTags = force ? cleanTags : Array.from(new Set([...(asset.tags || []), ...cleanTags]));
      const custom = { ...(asset.metadata?.custom || {}), autoTagAttempted: true };
      asset.tags = finalTags;
      asset.metadata = { ...(asset.metadata || {}), custom };

      window.dispatchEvent(
        new CustomEvent('asset-tags-updated', { detail: { assetId: asset.id, tags: finalTags } })
      );
      api.saveAssetMetadata?.(asset.id, { tags: finalTags, metadata: { custom } });
    } else {
      // A forced regenerate that comes back empty keeps whatever tags the asset
      // already had — better than a flaky model response wiping them out entirely.
      this.markAttempted(asset);
    }
    return 'ok';
  }

  private markAttempted(asset: Asset) {
    const api = getAssetAPI();
    const custom = { ...(asset.metadata?.custom || {}), autoTagAttempted: true };
    asset.metadata = { ...(asset.metadata || {}), custom };
    api?.saveAssetMetadata?.(asset.id, { metadata: { custom } });
  }
}

export const autoTagQueue = new AutoTagQueue();

function collectTagImagePaths(asset: Asset, hint?: string): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  const push = (value?: string) => {
    if (!value || value.startsWith('data:') || value.startsWith('blob:')) return;
    const path = assetUrlToPath(value) || (!value.startsWith('http') && !value.startsWith('asset:') ? value : null);
    if (!path || seen.has(path)) return;
    seen.add(path);
    out.push(path);
  };
  push(hint);
  push(asset.thumbnailUrl);
  return out;
}
