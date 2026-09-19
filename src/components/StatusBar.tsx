import React from 'react';
import { Cpu, Layers, RefreshCw, CheckCircle2, FolderTree, Tag, ListTodo } from 'lucide-react';
import { IndexingProgress, Asset } from '../types/asset';
import { useJobLogCompact } from '../hooks/useJobLog';
import { formatEta, type JobKindFilter } from '../services/jobLog';

interface StatusBarProps {
  totalCount: number;
  filteredCount: number;
  selectedAsset: Asset | null;
  selectedCount?: number;
  selectedAssets?: Asset[];
  indexingProgress: IndexingProgress;
  onOpenJobs?: (kind?: JobKindFilter) => void;
}

export const StatusBar: React.FC<StatusBarProps> = ({
  totalCount,
  filteredCount,
  selectedAsset,
  selectedCount = 0,
  selectedAssets = [],
  indexingProgress,
  onOpenJobs
}) => {
  const jobs = useJobLogCompact();

  const formatSize = (bytes: number) => {
    if (!bytes || bytes === 0) return '0 B';
    const k = 1024;
    const sizes = ['B', 'KB', 'MB', 'GB'];
    const i = Math.floor(Math.log(bytes) / Math.log(k));
    return parseFloat((bytes / Math.pow(k, i)).toFixed(1)) + ' ' + sizes[i];
  };

  const getFolderSnippet = (p?: string) => {
    if (!p) return '';
    const parts = p.split(/[\\/]/).filter(Boolean);
    return parts.length > 0 ? parts[parts.length - 1] : p;
  };

  const isDiscovering = indexingProgress.isIndexing && indexingProgress.phase === 'discovering';
  const totalSelectedSize = selectedAssets.reduce((sum, a) => sum + (a.size || 0), 0);
  const tagsLeft = jobs.kinds.tags.queued + jobs.kinds.tags.running;
  const jobsLeft = jobs.remaining;

  return (
    <footer className="status-bar">
      <div className="status-left">
        <span className="flex items-center gap-1.5">
          <Layers size={13} className="text-slate-400" />
          <span>
            {filteredCount === totalCount
              ? `${totalCount.toLocaleString()} assets`
              : `${filteredCount.toLocaleString()} of ${totalCount.toLocaleString()} assets`}
          </span>
        </span>

        {selectedCount > 0 && (
          <>
            <span className="text-slate-600">|</span>
            {selectedCount === 1 && selectedAsset ? (
              <span className="text-slate-300 truncate max-w-[280px]">
                Selected: <strong className="text-white">{selectedAsset.name}</strong> ({formatSize(selectedAsset.size)})
              </span>
            ) : (
              <span className="text-slate-300 truncate max-w-[280px]">
                Selected: <strong className="text-white">{selectedCount} items</strong> ({formatSize(totalSelectedSize)})
              </span>
            )}
          </>
        )}
      </div>

      <div className="status-right">
        {indexingProgress.isIndexing ? (
          isDiscovering ? (
            <button
              type="button"
              className="indexing-pill discovering jobs-status-btn"
              title={`Crawling directory structure: ${indexingProgress.currentFolder || ''}`}
              onClick={() => onOpenJobs?.('discovery')}
            >
              <FolderTree size={12} className="pulse-anim text-cyan-400" />
              <span>
                Discovering: <strong className="text-cyan-300 font-mono">{(indexingProgress.discoveredDirs || indexingProgress.totalDirs || 0).toLocaleString()}</strong> dirs
                {indexingProgress.currentFolder ? ` (${getFolderSnippet(indexingProgress.currentFolder)})` : ''}
                {indexingProgress.totalFound > 0 ? ` • ${indexingProgress.totalFound.toLocaleString()} assets` : ''}
              </span>
            </button>
          ) : (
            <button
              type="button"
              className="indexing-pill indexing jobs-status-btn"
              title={`Indexing files in: ${indexingProgress.currentFolder || ''}`}
              onClick={() => onOpenJobs?.('discovery')}
            >
              <RefreshCw size={12} className="spin-anim text-blue-400" />
              <span>
                Indexing: <strong className="text-blue-300 font-mono">{indexingProgress.scannedDirs || 0}/{indexingProgress.totalDirs || 0}</strong> dirs
                {` (${(indexingProgress.totalFound || indexingProgress.processed || 0).toLocaleString()} assets)`}
                {indexingProgress.queueRemaining && indexingProgress.queueRemaining > 0
                  ? ` • ${indexingProgress.queueRemaining} queued`
                  : ''}
              </span>
            </button>
          )
        ) : (
          <span className="flex items-center gap-1 text-slate-400">
            <CheckCircle2 size={12} className="text-emerald-400" />
            <span>Library in sync</span>
          </span>
        )}

        {tagsLeft > 0 && (
          <>
            <span className="text-slate-600">|</span>
            <button
              type="button"
              className="jobs-status-btn text-purple-300"
              title="Automatic background tagging — click to browse"
              onClick={() => onOpenJobs?.('tags')}
            >
              <Tag size={12} className="pulse-anim" />
              <span>
                Tagging: <strong className="font-mono">{tagsLeft}</strong> queued
              </span>
            </button>
          </>
        )}

        <span className="text-slate-600">|</span>
        <button
          type="button"
          className={`jobs-chip ${jobsLeft > 0 ? 'active' : ''}`}
          onClick={() => onOpenJobs?.('all')}
          title="Browse background jobs"
        >
          <ListTodo size={12} />
          {jobsLeft > 0 ? (
            <>
              <span>
                <strong className="font-mono">{jobsLeft.toLocaleString()}</strong> left
              </span>
              {jobs.etaMs != null && jobs.etaMs > 0 && (
                <span className="jobs-chip-eta">{formatEta(jobs.etaMs)}</span>
              )}
            </>
          ) : (
            <span>Jobs</span>
          )}
        </button>

        <span className="text-slate-600">|</span>
        <span className="flex items-center gap-1 text-slate-400" title="GPU Hardware Acceleration Active">
          <Cpu size={13} className="text-blue-400" />
          <span>GPU Accelerated</span>
        </span>
      </div>
    </footer>
  );
};
