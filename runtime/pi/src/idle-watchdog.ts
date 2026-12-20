export const DEFAULT_IDLE_TIMEOUT_MS = 180_000;

export function resolveIdleTimeoutMs(raw: string | undefined = process.env.FORGE_PI_IDLE_TIMEOUT_MS): number {
  const parsed = Number(raw);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : DEFAULT_IDLE_TIMEOUT_MS;
}

/**
 * Aborts a model invocation that stops producing events while no tool is running.
 * Tool execution pauses the timer so long builds are governed by run_command's own timeout.
 */
export class IdleWatchdog {
  private timer?: ReturnType<typeof setTimeout>;
  private active = false;
  private busyTools = 0;

  constructor(
    private readonly timeoutMs: () => number,
    private readonly onTimeout: (limitMs: number) => void,
  ) {}

  start(): void {
    this.active = true;
    this.busyTools = 0;
    this.touch();
  }

  stop(): void {
    this.active = false;
    this.clear();
  }

  touch(): void {
    this.clear();
    if (!this.active || this.busyTools > 0) return;
    const limit = this.timeoutMs();
    if (!(limit > 0)) return;
    // shortcut: a hard wall-clock idle limit; upgrade to provider-aware deadlines if slow reasoning models need longer gaps
    this.timer = setTimeout(() => {
      this.timer = undefined;
      if (!this.active || this.busyTools > 0) return;
      this.active = false;
      this.onTimeout(limit);
    }, limit);
    this.timer.unref?.();
  }

  toolStarted(): void {
    this.busyTools += 1;
    this.touch();
  }

  toolFinished(): void {
    this.busyTools = Math.max(0, this.busyTools - 1);
    this.touch();
  }

  private clear(): void {
    if (this.timer) clearTimeout(this.timer);
    this.timer = undefined;
  }
}
