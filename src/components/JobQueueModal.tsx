import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  X,
  ListTodo,
  Image,
  Tag,
  Sparkles,
  FolderTree,
  CheckCircle2,
  Loader2,
  AlertCircle,
  AlertTriangle,
  Clock,
  Trash2
} from 'lucide-react';
import { useOccludeNativeViewport } from '../utils/hwndOcclusion';
import { useJobLogCompact, useJobLogRecent } from '../hooks/useJobLog';
import {
  JOB_KIND_META,
  JOB_KINDS,
  formatDuration,
  formatEta,
  jobLog,
  type JobKind,
  type JobKindFilter,
  type JobRecord,
  type JobStatusFilter
} from '../services/jobLog';
import { thumbnailQueue } from '../services/thumbnailService';
import { autoTagQueue } from '../services/autoTagService';
import { nameQueue } from '../services/nameQueue';

interface JobQueueModalProps {
  isOpen: boolean;
  onClose: () => void;
  initialKind?: JobKindFilter;
}

const KIND_ICONS: Record<JobKind, React.ReactNode> = {
  thumbnail: <Image size={12} />,
  tags: <Tag size={12} />,
  naming: <Sparkles size={12} />,
  discovery: <FolderTree size={12} />
};

export const JobQueueModal: React.FC<JobQueueModalProps> = ({
  isOpen,
  onClose,
  initialKind = 'all'
}) => {
  const [kind, setKind] = useState<JobKindFilter>(initialKind);
  const [status, setStatus] = useState<JobStatusFilter>('all');
  const compact = useJobLogCompact(isOpen);
  const recent = useJobLogRecent(kind, status, isOpen);
  const listRef = useRef<HTMLDivElement>(null);

  useOccludeNativeViewport(isOpen);

  useEffect(() => {
    if (isOpen) setKind(initialKind);
  }, [isOpen, initialKind]);

  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isOpen, onClose]);

  const peeked = useMemo(() => {
    if (!isOpen) return [] as JobRecord[];
    if (status === 'completed' || status === 'failed') return [];
    const limit = 24;
    const rows: JobRecord[] = [];
    const kinds: JobKind[] =
      kind === 'all'
        ? ['thumbnail', 'tags', 'naming']
        : kind === 'thumbnail' || kind === 'tags' || kind === 'naming'
          ? [kind]
          : [];
    for (const k of kinds) {
      const items =
        k === 'thumbnail'
          ? thumbnailQueue.peekPending(limit)
          : k === 'tags'
            ? autoTagQueue.peekPending(limit)
            : nameQueue.peekPending(limit);
      const queued = compact.kinds[k].queued;
      for (const item of items) {
        rows.push({
          id: `queued:${k}:${item.id}`,
          kind: k,
          key: item.id,
          label: item.name,
          status: 'queued',
          enqueuedAt: 0
        });
      }
      if (items.length > 0 && queued > items.length) {
        rows.push({
          id: `queued:${k}:more`,
          kind: k,
          label: `${(queued - items.length).toLocaleString()} more waiting`,
          status: 'queued',
          enqueuedAt: 0
        });
      }
    }
    return rows;
  }, [isOpen, kind, status, compact]);

  const rows = useMemo(() => {
    if (status === 'completed' || status === 'failed') return recent;
    const runningIds = new Set(recent.filter((r) => r.status === 'running').map((r) => r.key).filter(Boolean));
    const queued = peeked.filter((p) => !p.key || !runningIds.has(p.key));
    return [...queued, ...recent];
  }, [peeked, recent, status]);

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => listRef.current,
    estimateSize: () => 40,
    overscan: 10
  });

  const activeKind = kind === 'all' ? null : compact.kinds[kind];
  const remaining = activeKind ? activeKind.queued + activeKind.running : compact.remaining;
  const completed = activeKind ? activeKind.completed : compact.completed;
  const failed = activeKind ? activeKind.failed : compact.failed;
  const eta = activeKind ? activeKind.etaMs : compact.etaMs;
  const holdMessage =
    kind === 'all'
      ? JOB_KINDS.map((k) => compact.kinds[k].hold).find(Boolean) || null
      : compact.kinds[kind].hold;

  const handleClear = useCallback(() => {
    jobLog.clearRecent();
  }, []);

  if (!isOpen) return null;

  return (
    <div className="modal-overlay" onClick={onClose}>
      <div className="modal-container jobs-modal-container" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <div className="modal-title-group">
            <div className="modal-icon-badge">
              <ListTodo size={16} className="text-blue-400" />
            </div>
            <div>
              <h3 className="modal-title">Background jobs</h3>
              <p className="modal-subtitle">Thumbnails, tags, names, and library scans</p>
            </div>
          </div>
          <button className="modal-close-btn" onClick={onClose} title="Close">
            <X size={16} />
          </button>
        </div>

        <div className="jobs-modal-body">
          <div className="jobs-kind-tabs" role="tablist">
            <KindTab
              active={kind === 'all'}
              label="All"
              remaining={compact.remaining}
              onClick={() => setKind('all')}
            />
            {JOB_KINDS.map((k) => (
              <KindTab
                key={k}
                active={kind === k}
                icon={KIND_ICONS[k]}
                label={JOB_KIND_META[k].short}
                remaining={compact.kinds[k].queued + compact.kinds[k].running}
                onClick={() => setKind(k)}
              />
            ))}
          </div>

          {holdMessage && (
            <div className="jobs-hold-banner">{holdMessage}</div>
          )}

          <div className="jobs-stat-row">
            <StatCard
              label="Left"
              value={remaining.toLocaleString()}
              hint={activeKind ? `${activeKind.running} running` : `${compact.running} running`}
              tone={remaining > 0 ? 'active' : 'idle'}
            />
            <StatCard
              label="Completed"
              value={completed.toLocaleString()}
              hint={failed > 0 ? `${failed.toLocaleString()} failed` : 'this session'}
              tone="ok"
            />
            <StatCard
              label="ETA"
              value={remaining > 0 ? formatEta(eta) : 'done'}
              hint={
                activeKind?.avgDurationMs
                  ? `${formatDuration(activeKind.avgDurationMs)} avg`
                  : compact.remaining > 0
                    ? 'from recent jobs'
                    : 'nothing queued'
              }
              tone="eta"
            />
          </div>

          <div className="jobs-status-filters">
            {(['all', 'active', 'completed', 'failed'] as JobStatusFilter[]).map((s) => (
              <button
                key={s}
                className={`jobs-filter-chip ${status === s ? 'active' : ''}`}
                onClick={() => setStatus(s)}
              >
                {s === 'all' ? 'All' : s === 'active' ? 'Active' : s === 'completed' ? 'Completed' : 'Failed'}
              </button>
            ))}
            <button className="jobs-filter-chip jobs-clear-btn" onClick={handleClear} title="Clear finished log">
              <Trash2 size={11} />
              Clear log
            </button>
          </div>

          <div className="jobs-list" ref={listRef}>
            {rows.length === 0 ? (
              <div className="jobs-empty">
                <CheckCircle2 size={18} className="text-emerald-400" />
                <span>
                  {status === 'failed'
                    ? 'No failed jobs this session'
                    : status === 'completed'
                      ? 'No completed jobs in the log yet'
                      : remaining > 0
                        ? 'Waiting on the queue — items appear here as they start'
                        : 'No background work right now'}
                </span>
              </div>
            ) : (
              <div
                className="jobs-list-inner"
                style={{ height: virtualizer.getTotalSize() }}
              >
                {virtualizer.getVirtualItems().map((vi) => {
                  const job = rows[vi.index];
                  return (
                    <div
                      key={job.id}
                      className={`jobs-row jobs-row-${job.status}`}
                      style={{
                        position: 'absolute',
                        top: 0,
                        left: 0,
                        width: '100%',
                        height: vi.size,
                        transform: `translateY(${vi.start}px)`
                      }}
                    >
                      <span className="jobs-row-icon">{rowIcon(job)}</span>
                      <span className="jobs-row-kind">{JOB_KIND_META[job.kind].short}</span>
                      <span className="jobs-row-label" title={job.detail || job.label}>
                        {job.label}
                        {job.detail ? <span className="jobs-row-detail">{job.detail}</span> : null}
                      </span>
                      <span className="jobs-row-meta">{rowMeta(job)}</span>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};

function KindTab({
  active,
  label,
  remaining,
  icon,
  onClick
}: {
  active: boolean;
  label: string;
  remaining: number;
  icon?: React.ReactNode;
  onClick: () => void;
}) {
  return (
    <button className={`jobs-kind-tab ${active ? 'active' : ''}`} onClick={onClick} role="tab" aria-selected={active}>
      {icon}
      <span>{label}</span>
      {remaining > 0 && <span className="jobs-kind-count">{remaining.toLocaleString()}</span>}
    </button>
  );
}

function StatCard({
  label,
  value,
  hint,
  tone
}: {
  label: string;
  value: string;
  hint: string;
  tone: 'active' | 'ok' | 'eta' | 'idle';
}) {
  return (
    <div className={`jobs-stat-card tone-${tone}`}>
      <div className="jobs-stat-label">{label}</div>
      <div className="jobs-stat-value">{value}</div>
      <div className="jobs-stat-hint">{hint}</div>
    </div>
  );
}

function rowIcon(job: JobRecord) {
  if (job.status === 'running') return <Loader2 size={12} className="spin-anim text-blue-400" />;
  if (job.status === 'failed') return <AlertCircle size={12} className="text-rose-400" />;
  if (job.status === 'interrupted') return <AlertTriangle size={12} className="text-amber-400" />;
  if (job.status === 'queued') return <Clock size={12} className="text-slate-500" />;
  return <CheckCircle2 size={12} className="text-emerald-400" />;
}

function rowMeta(job: JobRecord): string {
  if (job.status === 'queued') return 'queued';
  if (job.status === 'running') return 'running';
  if (job.status === 'failed') return job.error ? truncate(job.error, 36) : 'failed';
  if (job.status === 'interrupted') return job.error ? truncate(job.error, 36) : 'interrupted';
  return formatDuration(job.durationMs);
}

function truncate(s: string, n: number): string {
  return s.length > n ? `${s.slice(0, n - 1)}…` : s;
}
