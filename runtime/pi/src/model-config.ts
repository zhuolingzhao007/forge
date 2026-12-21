import { statSync } from "node:fs";
import { join } from "node:path";

export type StampReader = (agentDir: string) => string;

function fileStamp(path: string): string {
  try {
    const stat = statSync(path, { bigint: true });
    return `${stat.mtimeNs}:${stat.ctimeNs}:${stat.size}`;
  } catch {
    return "missing";
  }
}

/**
 * Cheap invalidation key for the two files the Pi SDK reads at startup.
 * Nanosecond timestamps avoid missing a rapid settings save; size covers
 * filesystems with coarse timestamps.
 */
export function modelConfigStamp(agentDir: string): string {
  return `models=${fileStamp(join(agentDir, "models.json"))}|auth=${fileStamp(join(agentDir, "auth.json"))}`;
}

/**
 * Caches the last accepted config stamp so hot reloads only touch the Pi
 * SDK's auth/model registries when models.json or auth.json actually change.
 * The constructor snapshots the current stamp because the SDK has already
 * loaded both files at that point.
 */
export class ModelConfigStampCache {
  private stamp: string;

  constructor(
    private readonly agentDir: string,
    private readonly readStamp: StampReader = modelConfigStamp,
  ) {
    this.stamp = readStamp(agentDir);
  }

  /**
   * Returns the new stamp when the on-disk config differs from the cached one,
   * otherwise undefined. The cache is not updated until commit() is called so
   * a failed reload is retried on the next check.
   */
  pendingChange(): string | undefined {
    const next = this.readStamp(this.agentDir);
    return next === this.stamp ? undefined : next;
  }

  /** Accepts a stamp returned by pendingChange() after the reload succeeded. */
  commit(stamp: string): void {
    this.stamp = stamp;
  }

  /** Treats the current on-disk config as the cached baseline. */
  reset(): void {
    this.stamp = this.readStamp(this.agentDir);
  }

  get current(): string {
    return this.stamp;
  }
}
