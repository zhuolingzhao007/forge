/** Single loop driving task polling for chat runs and missions.
 *  Runs poll every tick and missions every `missionEveryTicks` ticks. */
export function startTaskPolling(opts: {
  tickMs: number;
  pollRuns: () => void | Promise<void>;
  pollMission: () => void | Promise<void>;
  missionEveryTicks: number;
}): number {
  let ticks = 0;
  return setInterval(() => {
    ticks += 1;
    void opts.pollRuns();
    if (ticks % Math.max(1, opts.missionEveryTicks) === 0) {
      void opts.pollMission();
    }
  }, opts.tickMs);
}
