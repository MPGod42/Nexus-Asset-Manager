import { useEffect, useState } from 'react';
import {
  jobLog,
  type JobKindFilter,
  type JobLogCompact,
  type JobRecord,
  type JobStatusFilter
} from '../services/jobLog';

/** Compact counts + ETA. Throttled inside jobLog so the status bar does not re-render per job. */
export function useJobLogCompact(enabled = true): JobLogCompact {
  const [snap, setSnap] = useState<JobLogCompact>(() => jobLog.getCompact());
  useEffect(() => {
    if (!enabled) return;
    return jobLog.subscribe(setSnap);
  }, [enabled]);
  return snap;
}

/** Recent + running records. Only subscribe while the jobs modal is open. */
export function useJobLogRecent(
  kind: JobKindFilter,
  status: JobStatusFilter,
  enabled: boolean
): JobRecord[] {
  const [rows, setRows] = useState<JobRecord[]>(() =>
    enabled ? jobLog.getRecent(kind, status) : []
  );

  useEffect(() => {
    if (!enabled) {
      setRows([]);
      return;
    }
    const pull = () => setRows(jobLog.getRecent(kind, status));
    pull();
    return jobLog.subscribe(pull);
  }, [kind, status, enabled]);

  return rows;
}
