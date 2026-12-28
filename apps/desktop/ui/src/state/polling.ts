import type { SyncVersion, SyncWaitRequest, SyncWaitResponse } from "../api/generated";

const RECONCILE_MS = 2000;
const BATCH_MS = 100;

/** One bounded wait per active selection. A wake only invalidates the
 * corresponding read. Durable cursors advance in the readers themselves. */
export function startTaskSync(opts: {
  runs: boolean;
  mission: boolean;
  wait: (request: SyncWaitRequest) => Promise<SyncWaitResponse>;
  pollRuns: (epoch?: string) => Promise<void>;
  pollMission: (detail: boolean, trace: boolean) => Promise<void>;
  pollProject?: (changed: boolean, epoch?: string) => Promise<void>;
}) {
  if (!opts.runs && !opts.mission && !opts.pollProject) return;
  let stopped = false;
  let timer: number | undefined;
  let since: SyncVersion | undefined;
  let reconcileAt = Date.now() + RECONCILE_MS;
  let retryMs = 250;

  async function cycle() {
    const started = Date.now();
    let delay = BATCH_MS;
    try {
      const { version, timedOut } = await opts.wait({
        runs: opts.runs,
        mission: opts.mission,
        project: !!opts.pollProject,
        since,
        waitMs: Math.max(0, reconcileAt - started),
      });
      if (stopped) return;
      const restarted = !!since && since.epoch !== version.epoch;
      // Busy chat traffic must not postpone checking edits from other processes.
      const reconcile = !since || restarted || timedOut || Date.now() >= reconcileAt;
      const runs = reconcile || since?.runs !== version.runs;
      const detail = reconcile || since?.mission !== version.mission;
      const trace = reconcile || since?.trace !== version.trace;
      if (reconcile) reconcileAt = Date.now() + RECONCILE_MS;
      await Promise.all([
        opts.runs && runs && opts.pollRuns(version.epoch),
        opts.mission && (detail || trace) && opts.pollMission(detail, trace),
        opts.pollProject?.(!since || since.project !== version.project, version.epoch),
      ]);
      since = version;
      retryMs = 250;
    } catch {
      if (stopped) return;
      // A missing bridge or broken wait can still leave the read routes usable.
      delay = retryMs;
      retryMs = Math.min(RECONCILE_MS, retryMs * 2);
      await Promise.allSettled([
        opts.runs && opts.pollRuns(),
        opts.mission && opts.pollMission(true, true),
        opts.pollProject?.(true),
      ]);
    }
    if (!stopped) timer = setTimeout(cycle, Math.max(0, delay - (Date.now() - started)));
  }

  void cycle();
  return () => {
    stopped = true;
    if (timer !== undefined) clearTimeout(timer);
  };
}
