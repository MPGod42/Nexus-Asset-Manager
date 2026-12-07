import { AssetFilter } from '../domain/AssetFilter';
import type { IndexingProgress } from '../types/asset';

export type JobKind = 'thumbnail' | 'tags' | 'naming' | 'discovery';
export type JobStatus = 'queued' | 'running' | 'completed' | 'failed' | 'interrupted';
export type JobKindFilter = JobKind | 'all';
export type JobStatusFilter = 'all' | 'active' | 'completed' | 'failed';

export const JOB_KINDS: JobKind[] = ['thumbnail', 'tags', 'naming', 'discovery'];

export const JOB_KIND_META: Record<JobKind, { label: string; short: string }> = {
  thumbnail: { label: 'Thumbnails', short: 'Thumbs' },
  tags: { label: 'Tags', short: 'Tags' },
  naming: { label: 'Name generation', short: 'Names' },
  discovery: { label: 'Discovery', short: 'Scan' }
};

export interface JobRecord {
  id: string;
  kind: JobKind;
  key?: string;
  label: string;
  detail?: string;
  /** Filesystem path of the asset or scan root this job is working on. */
  path?: string;
  /** Mounted library folder this job belongs to (resolved from `path` when omitted). */
  folderPath?: string;
  status: JobStatus;
  enqueuedAt: number;
  startedAt?: number;
  finishedAt?: number;
  durationMs?: number;
  error?: string;
}

export interface JobKindSnapshot {
  kind: JobKind;
  queued: number;
  running: number;
  completed: number;
  failed: number;
  avgDurationMs: number;
  etaMs: number | null;
  hold: string | null;
}

export interface JobLogCompact {
  kinds: Record<JobKind, JobKindSnapshot>;
  remaining: number;
  running: number;
  completed: number;
  failed: number;
  etaMs: number | null;
}

export interface JobLogOptions {
  throttleMs?: number;
  maxRecent?: number;
  durationWindow?: number;
  now?: () => number;
}

const DEFAULT_THROTTLE_MS = 200;
const DEFAULT_MAX_RECENT = 300;
const DEFAULT_DURATION_WINDOW = 24;

function emptyKind(kind: JobKind): JobKindSnapshot {
  return {
    kind,
    queued: 0,
    running: 0,
    completed: 0,
    failed: 0,
    avgDurationMs: 0,
    etaMs: null,
    hold: null
  };
}

function computeEta(queued: number, running: number, avgDurationMs: number): number | null {
  const remaining = queued + running;
  if (remaining <= 0) return 0;
  if (avgDurationMs <= 0) return null;
  const workers = Math.max(running, 1);
  return Math.round((remaining * avgDurationMs) / workers);
}

export function formatEta(ms: number | null | undefined): string {
  if (ms == null) return '—';
  if (ms <= 0) return 'done';
  if (ms < 1500) return 'a moment';
  const sec = Math.round(ms / 1000);
  if (sec < 60) return `~${sec}s`;
  const min = Math.floor(sec / 60);
  const rem = sec % 60;
  if (min < 60) return rem > 0 ? `~${min}m ${rem}s` : `~${min}m`;
  const hr = Math.floor(min / 60);
  const m = min % 60;
  return m > 0 ? `~${hr}h ${m}m` : `~${hr}h`;
}

export function formatDuration(ms: number | undefined): string {
  if (ms == null || !Number.isFinite(ms)) return '—';
  if (ms < 1000) return `${Math.max(1, Math.round(ms))}ms`;
  if (ms < 10_000) return `${(ms / 1000).toFixed(1)}s`;
  return formatEta(ms).replace(/^~/, '');
}

export class JobLog {
  private readonly throttleMs: number;
  private readonly maxRecent: number;
  private readonly durationWindow: number;
  private readonly now: () => number;

  private seq = 0;
  private queued: Record<JobKind, number> = {
    thumbnail: 0,
    tags: 0,
    naming: 0,
    discovery: 0
  };
  private completed: Record<JobKind, number> = {
    thumbnail: 0,
    tags: 0,
    naming: 0,
    discovery: 0
  };
  private failed: Record<JobKind, number> = {
    thumbnail: 0,
    tags: 0,
    naming: 0,
    discovery: 0
  };
  private durations: Record<JobKind, number[]> = {
    thumbnail: [],
    tags: [],
    naming: [],
    discovery: []
  };
  private running = new Map<string, JobRecord>();
  private runningByKey = new Map<string, string>();
  private recent: Array<JobRecord | undefined>;
  private recentHead = 0;
  private recentCount = 0;

  /** One visible library operation per mounted root, not one synthetic global scan. */
  private discoveryJobs = new Map<string, { id: string; startedAt: number; queued: number; etaMs: number | null }>();
  /** Longest-prefix first so nested mounts resolve to the inner folder. */
  private mountedFolders: string[] = [];
  /** Canonical roots that have been unmounted; jobs must not be accepted until remounted. */
  private blockedFolders: string[] = [];
  private hold: Record<JobKind, string | null> = {
    thumbnail: null,
    tags: null,
    naming: null,
    discovery: null
  };

  private listeners = new Set<(snap: JobLogCompact) => void>();
  private notifyTimer: ReturnType<typeof setTimeout> | null = null;
  private pendingNotify = false;

  constructor(options: JobLogOptions = {}) {
    this.throttleMs = options.throttleMs ?? DEFAULT_THROTTLE_MS;
    this.maxRecent = options.maxRecent ?? DEFAULT_MAX_RECENT;
    this.durationWindow = options.durationWindow ?? DEFAULT_DURATION_WINDOW;
    this.now = options.now ?? (() => Date.now());
    this.recent = new Array(this.maxRecent);
  }

  subscribe(listener: (snap: JobLogCompact) => void): () => void {
    this.listeners.add(listener);
    listener(this.getCompact());
    return () => {
      this.listeners.delete(listener);
    };
  }

  getCompact(): JobLogCompact {
    const kinds = {} as Record<JobKind, JobKindSnapshot>;
    let remaining = 0;
    let running = 0;
    let completed = 0;
    let failed = 0;
    let etaMs: number | null = 0;

    for (const kind of JOB_KINDS) {
      const snap = this.snapshotKind(kind);
      kinds[kind] = snap;
      remaining += snap.queued + snap.running;
      running += snap.running;
      completed += snap.completed;
      failed += snap.failed;
      if (snap.queued + snap.running > 0) {
        if (snap.etaMs == null) {
          if (etaMs === 0) etaMs = null;
        } else if (etaMs != null) {
          etaMs = Math.max(etaMs, snap.etaMs);
        }
      }
    }

    if (remaining === 0) etaMs = 0;

    return { kinds, remaining, running, completed, failed, etaMs };
  }

  getRunning(): JobRecord[] {
    return Array.from(this.running.values()).sort((a, b) => (b.startedAt || 0) - (a.startedAt || 0));
  }

  getRecent(kind: JobKindFilter = 'all', status: JobStatusFilter = 'all'): JobRecord[] {
    const out: JobRecord[] = [];

    if (status === 'all' || status === 'active') {
      for (const job of this.getRunning()) {
        if (kind !== 'all' && job.kind !== kind) continue;
        out.push(job);
      }
    }

    if (status !== 'active') {
      for (let i = 0; i < this.recentCount; i++) {
        const idx = (this.recentHead - 1 - i + this.maxRecent) % this.maxRecent;
        const job = this.recent[idx];
        if (!job) continue;
        if (kind !== 'all' && job.kind !== kind) continue;
        if (status === 'completed' && job.status !== 'completed') continue;
        if (status === 'failed' && job.status !== 'failed') continue;
        out.push(job);
      }
    }

    return out;
  }

  setQueueDepth(kind: JobKind, queued: number, _runningHint?: number): void {
    const next = Math.max(0, queued | 0);
    if (this.queued[kind] === next) return;
    this.queued[kind] = next;
    this.scheduleNotify();
  }

  setHold(kind: JobKind, message: string | null): void {
    if (this.hold[kind] === message) return;
    this.hold[kind] = message;
    this.scheduleNotify();
  }

  setMountedFolders(paths: string[]): void {
    const unique: string[] = [];
    const seen = new Set<string>();
    for (const raw of paths) {
      const norm = AssetFilter.canonicalPath(raw);
      if (!norm || seen.has(norm)) continue;
      seen.add(norm);
      unique.push(norm);
    }
    unique.sort((a, b) => b.length - a.length);
    this.mountedFolders = unique;
    if (this.blockedFolders.length > 0) {
      this.blockedFolders = this.blockedFolders.filter((blocked) => !seen.has(blocked));
    }
  }

  /** Mark a library root as gone so later scan batches cannot re-queue its jobs. */
  blockFolder(folderPath: string): void {
    const norm = AssetFilter.canonicalPath(folderPath);
    if (!norm) return;
    this.mountedFolders = this.mountedFolders.filter((f) => f !== norm);
    if (!this.blockedFolders.includes(norm)) {
      this.blockedFolders.push(norm);
      this.blockedFolders.sort((a, b) => b.length - a.length);
    }
  }

  isPathActive(path?: string, dirPath?: string): boolean {
    if (this.blockedFolders.length === 0) return true;
    if (path && this.pathIsBlocked(path)) return false;
    if (dirPath && this.pathIsBlocked(dirPath)) return false;
    return true;
  }

  folderForPath(path: string | undefined): string | undefined {
    if (!path) return undefined;
    const asset = AssetFilter.canonicalPath(path);
    if (!asset) return undefined;
    for (const folder of this.mountedFolders) {
      if (asset === folder || asset.startsWith(`${folder}/`)) return folder;
    }
    return undefined;
  }

  beginWork(
    kind: JobKind,
    info: { label: string; key?: string; detail?: string; path?: string; folderPath?: string }
  ): string {
    if (info.key) {
      const existing = this.runningByKey.get(`${kind}:${info.key}`);
      if (existing && this.running.has(existing)) {
        const job = this.running.get(existing)!;
        job.label = info.label;
        if (info.detail !== undefined) job.detail = info.detail;
        if (info.path !== undefined) job.path = info.path;
        if (info.folderPath !== undefined) job.folderPath = info.folderPath;
        else if (!job.folderPath && (info.path || job.path)) {
          job.folderPath = this.folderForPath(info.path || job.path);
        }
        this.scheduleNotify();
        return existing;
      }
    }

    const now = this.now();
    const id = `${kind}-${++this.seq}`;
    const path = info.path;
    const folderPath = info.folderPath ?? this.folderForPath(path) ?? this.folderForPath(info.key);
    const job: JobRecord = {
      id,
      kind,
      key: info.key,
      label: info.label,
      detail: info.detail,
      path,
      folderPath,
      status: 'running',
      enqueuedAt: now,
      startedAt: now
    };
    this.running.set(id, job);
    if (info.key) this.runningByKey.set(`${kind}:${info.key}`, id);
    this.scheduleNotify();
    return id;
  }

  updateWork(id: string, patch: { label?: string; detail?: string }): void {
    const job = this.running.get(id);
    if (!job) return;
    if (patch.label !== undefined) job.label = patch.label;
    if (patch.detail !== undefined) job.detail = patch.detail;
    this.scheduleNotify();
  }

  finishWork(id: string, status: 'completed' | 'failed' | 'interrupted', error?: string): void {
    const job = this.running.get(id);
    if (!job) return;
    this.running.delete(id);
    if (job.key) this.runningByKey.delete(`${job.kind}:${job.key}`);

    const now = this.now();
    job.status = status;
    job.finishedAt = now;
    job.durationMs = job.startedAt != null ? Math.max(0, now - job.startedAt) : 0;
    if (error) job.error = error;

    if (status === 'completed') {
      this.completed[job.kind] += 1;
      if (job.durationMs > 0) this.pushDuration(job.kind, job.durationMs);
    } else if (status === 'failed') {
      this.failed[job.kind] += 1;
    }

    this.pushRecent(job);
    this.scheduleNotify();
  }

  dismissWork(id: string): void {
    const job = this.running.get(id);
    if (!job) return;
    this.running.delete(id);
    if (job.key) this.runningByKey.delete(`${job.kind}:${job.key}`);
    for (const [folder, discovery] of this.discoveryJobs) {
      if (discovery.id === id) this.discoveryJobs.delete(folder);
    }
    this.recomputeDiscoveryQueue();
    this.scheduleNotify();
  }

  /**
   * Drop in-flight log rows that belong to an unmounted folder.
   * Queue depths are owned by the worker services; they emit after they drain.
   */
  dropForFolder(folderPath: string, assetIds?: Set<string>): void {
    if (!folderPath && (!assetIds || assetIds.size === 0)) return;
    const ids: string[] = [];
    for (const job of this.running.values()) {
      if (this.jobBelongsToFolder(job, folderPath, assetIds)) ids.push(job.id);
    }
    for (const id of ids) this.dismissWork(id);
  }

  dropAll(): void {
    const ids = Array.from(this.running.keys());
    for (const id of ids) this.dismissWork(id);
    this.queued.thumbnail = 0;
    this.queued.tags = 0;
    this.queued.naming = 0;
    this.queued.discovery = 0;
    this.discoveryJobs.clear();
    this.blockedFolders = [];
    this.scheduleNotify();
  }

  syncDiscovery(progress: IndexingProgress): void {
    // Completion is intentionally handled by completeDiscovery(). A global false
    // progress event is not a terminal signal when other roots are still active.
    if (!progress?.isIndexing || !progress.folderPath) return;

    const folderKey = AssetFilter.canonicalPath(progress.folderPath) || progress.folderPath;
    const folder = progress.currentFolder || progress.folderPath;
    const snippet = folder ? folder.split(/[\\/]/).filter(Boolean).pop() : undefined;
    const label =
      progress.phase === 'discovering'
        ? `Discovering ${(progress.discoveredDirs || progress.totalDirs || 0).toLocaleString()} folders`
        : `Indexing ${progress.scannedDirs || 0}/${progress.totalDirs || 0} folders`;
    const detail = snippet
      ? `${snippet}${progress.totalFound ? ` · ${progress.totalFound.toLocaleString()} assets` : ''}`
      : progress.totalFound
        ? `${progress.totalFound.toLocaleString()} assets`
        : undefined;

    let discovery = this.discoveryJobs.get(folderKey);
    if (!discovery) {
      const startedAt = this.now();
      discovery = {
        id: this.beginWork('discovery', {
          key: folderKey,
          label,
          detail,
          path: progress.folderPath,
          folderPath: progress.folderPath
        }),
        startedAt,
        queued: 0,
        etaMs: null
      };
      this.discoveryJobs.set(folderKey, discovery);
    } else {
      this.updateWork(discovery.id, { label, detail });
    }

    const remainingDirs = Math.max(0, (progress.totalDirs || 0) - (progress.scannedDirs || 0));
    // While crawling we don't know remaining work — the running job is the signal.
    // `remainingDirs` and `queueRemaining` both measure remaining dirs, so take max
    // rather than adding them (which previously double-counted the discovery queue).
    const queued =
      progress.phase === 'discovering'
        ? 0
        : Math.max(remainingDirs, Math.max(0, progress.queueRemaining || 0));
    discovery.queued = queued;

    if (
      progress.phase !== 'discovering' &&
      (progress.totalDirs || 0) > 0 &&
      (progress.scannedDirs || 0) > 0 &&
      discovery.startedAt
    ) {
      const elapsed = Math.max(1, this.now() - discovery.startedAt);
      const rate = (progress.scannedDirs || 0) / elapsed;
      discovery.etaMs = rate > 0 ? Math.round(remainingDirs / rate) : null;
    } else {
      discovery.etaMs = null;
    }

    this.recomputeDiscoveryQueue();
    this.scheduleNotify();
  }

  /** Native scan:complete is the terminal event for exactly one mounted root. */
  completeDiscovery(folderPath: string): void {
    this.finishDiscovery(folderPath, 'completed');
  }

  /** Cancellation is distinct from a failed scan and remains visible in the history. */
  interruptDiscovery(folderPath: string, reason?: string): void {
    this.finishDiscovery(folderPath, 'interrupted', reason);
  }

  /** Reconcile active discovery jobs against the authoritative folder statuses.
   * Any discovery entry whose folder is no longer `'scanning'` is cleaned up so
   * stale counts can never linger after a fast scan or restart. */
  reconcileDiscoveryFolders(scanningFolderPaths: Iterable<string>): void {
    const active = new Set<string>();
    for (const p of scanningFolderPaths) {
      const key = AssetFilter.canonicalPath(p) || p;
      if (key) active.add(key);
    }
    let changed = false;
    for (const [key, discovery] of [...this.discoveryJobs]) {
      if (!active.has(key)) {
        this.discoveryJobs.delete(key);
        this.finishWork(discovery.id, 'completed');
        changed = true;
      }
    }
    if (changed || (this.discoveryJobs.size === 0 && this.queued.discovery > 0)) {
      this.recomputeDiscoveryQueue();
      this.scheduleNotify();
    }
  }

  private finishDiscovery(folderPath: string, status: 'completed' | 'interrupted', reason?: string): void {
    const key = AssetFilter.canonicalPath(folderPath) || folderPath;
    const discovery = this.discoveryJobs.get(key);
    if (!discovery) {
      if (this.discoveryJobs.size === 0 && this.queued.discovery > 0) {
        this.recomputeDiscoveryQueue();
        this.scheduleNotify();
      }
      return;
    }
    this.discoveryJobs.delete(key);
    this.recomputeDiscoveryQueue();
    this.finishWork(discovery.id, status, reason);
  }

  clearRecent(): void {
    this.recent = new Array(this.maxRecent);
    this.recentHead = 0;
    this.recentCount = 0;
    this.scheduleNotify();
  }

  /** Deliver a pending coalesced notification immediately. */
  flush(): void {
    if (this.notifyTimer) {
      clearTimeout(this.notifyTimer);
      this.notifyTimer = null;
    }
    if (!this.pendingNotify && this.listeners.size === 0) return;
    this.pendingNotify = false;
    this.emit();
  }

  private pathIsBlocked(path: string): boolean {
    const asset = AssetFilter.canonicalPath(path);
    if (!asset) return false;
    for (const blocked of this.blockedFolders) {
      if (asset === blocked || asset.startsWith(`${blocked}/`)) return true;
    }
    return false;
  }

  private jobBelongsToFolder(job: JobRecord, folderPath: string, assetIds?: Set<string>): boolean {
    if (assetIds && job.key && assetIds.has(job.key)) return true;
    if (folderPath) {
      if (job.folderPath && AssetFilter.isPathInsideFolder(job.folderPath, folderPath)) return true;
      if (job.path && AssetFilter.isPathInsideFolder(job.path, folderPath)) return true;
      if (job.key && AssetFilter.isPathInsideFolder(job.key, folderPath)) return true;
    }
    if (job.path && !this.isPathActive(job.path)) return true;
    if (job.folderPath && !this.isPathActive(job.folderPath)) return true;
    return false;
  }

  private snapshotKind(kind: JobKind): JobKindSnapshot {
    let running = 0;
    for (const job of this.running.values()) {
      if (job.kind === kind) running += 1;
    }
    const avgDurationMs = average(this.durations[kind]);
    const etaMs =
      kind === 'discovery' && this.queued.discovery + running > 0 && this.discoveryEtaMs() != null
        ? this.discoveryEtaMs()
        : computeEta(this.queued[kind], running, avgDurationMs);
    return {
      kind,
      queued: this.queued[kind],
      running,
      completed: this.completed[kind],
      failed: this.failed[kind],
      avgDurationMs,
      etaMs,
      hold: this.hold[kind]
    };
  }

  private pushDuration(kind: JobKind, ms: number): void {
    const bucket = this.durations[kind];
    bucket.push(ms);
    if (bucket.length > this.durationWindow) bucket.shift();
  }

  private recomputeDiscoveryQueue(): void {
    let queued = 0;
    for (const discovery of this.discoveryJobs.values()) queued += discovery.queued;
    this.queued.discovery = queued;
  }

  private discoveryEtaMs(): number | null {
    let eta: number | null = null;
    for (const discovery of this.discoveryJobs.values()) {
      if (discovery.etaMs == null) continue;
      eta = eta == null ? discovery.etaMs : Math.max(eta, discovery.etaMs);
    }
    return eta;
  }

  private pushRecent(job: JobRecord): void {
    this.recent[this.recentHead] = job;
    this.recentHead = (this.recentHead + 1) % this.maxRecent;
    if (this.recentCount < this.maxRecent) this.recentCount += 1;
  }

  private scheduleNotify(): void {
    this.pendingNotify = true;
    if (this.listeners.size === 0) return;
    if (this.throttleMs <= 0) {
      this.pendingNotify = false;
      this.emit();
      return;
    }
    if (this.notifyTimer) return;
    this.notifyTimer = setTimeout(() => {
      this.notifyTimer = null;
      this.pendingNotify = false;
      this.emit();
    }, this.throttleMs);
  }

  private emit(): void {
    if (this.listeners.size === 0) return;
    const snap = this.getCompact();
    for (const listener of this.listeners) listener(snap);
  }
}

function average(values: number[]): number {
  if (values.length === 0) return 0;
  let sum = 0;
  for (const v of values) sum += v;
  return sum / values.length;
}

export const jobLog = new JobLog();
