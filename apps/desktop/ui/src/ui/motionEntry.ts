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
