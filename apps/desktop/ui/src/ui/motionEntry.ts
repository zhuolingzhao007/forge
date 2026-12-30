/** Tracks insertions only within one mounted view; a new scope establishes a baseline. */
export function createEntryTracker(initialScope: string, initialKeys: string[], waitForContent = false) {
  let scope = initialScope;
  let seen = new Set(initialKeys);
  let waiting = waitForContent && initialKeys.length === 0;
  return (nextScope: string, keys: string[]) => {
    const baseline = nextScope !== scope || waiting;
    const added = new Set(baseline ? [] : keys.filter((key) => !seen.has(key)));
    scope = nextScope;
    seen = new Set(keys);
    waiting = waitForContent && baseline && keys.length === 0;
    return added;
  };
}

/** Phase identity excludes growing text so streaming never restarts a transition. */
export function chatMotionPhase(running: boolean, pending: boolean, error: boolean, status: string, lastKind?: string) {
  if (error || status === "failed") return "failed";
  if (status === "cancelled") return "cancelled";
  if (status === "paused") return "paused";
  if (status === "interrupted") return "interrupted";
  if (!running) return status === "completed" ? "completed" : "ended";
  if (pending) return "approval";
  if (lastKind === "thinking") return "thinking";
  if (lastKind === "tools") return "tools";
  if (lastKind === "text") return "answer";
  return "waiting";
}
