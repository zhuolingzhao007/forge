export type DiffLine = { text: string; kind: "add" | "del" | "hunk" | "ctx" };

/** Splits unified diff text into render-ready lines, dropping file headers. */
export function parseDiffLines(diff: string): DiffLine[] {
  const out: DiffLine[] = [];
  for (const raw of diff.split("\n")) {
    if (raw.startsWith("---") || raw.startsWith("+++") || raw.startsWith("diff --git") || raw.startsWith("index ")) {
      continue;
    }
    if (raw.startsWith("@@")) out.push({ text: raw, kind: "hunk" });
    else if (raw.startsWith("+")) out.push({ text: raw, kind: "add" });
    else if (raw.startsWith("-")) out.push({ text: raw, kind: "del" });
    else out.push({ text: raw, kind: "ctx" });
  }
  return out;
}

export function diffLineClass(kind: DiffLine["kind"]): string {
  if (kind === "add") return "text-success";
  if (kind === "del") return "text-danger";
  if (kind === "hunk") return "text-accent";
  return "text-muted-foreground";
}

/** Number of hunks in a unified diff (`@@` headers). */
export function diffHunkCount(diff: string): number {
  let n = 0;
  for (const raw of diff.split("\n")) {
    if (raw.startsWith("@@")) n += 1;
  }
  return n;
}

/** Added and removed line counts in a unified diff. */
export function diffStats(diff: string): { additions: number; deletions: number } {
  let additions = 0;
  let deletions = 0;
  for (const line of parseDiffLines(diff)) {
    if (line.kind === "add") additions += 1;
    else if (line.kind === "del") deletions += 1;
  }
  return { additions, deletions };
}

/** A unified diff created from an empty file (`@@ -0,0 +1,N @@`). */
export function isNewFileDiff(diff: string): boolean {
  return /^@@ -0,0 \+/m.test(diff);
}

/**
 * New-file line numbers (1-based) added by a unified diff, for highlighting
 * added rows in the read-only full-file view. Deleted lines have no line in
 * the new file, so they are not listed.
 */
export function addedLineNumbers(diff: string): number[] {
  const out: number[] = [];
  let newLine = 0;
  let inHunk = false;
  for (const raw of diff.split("\n")) {
    if (raw.startsWith("@@")) {
      const m = raw.match(/^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
      if (m) {
        newLine = Number(m[1]);
        inHunk = true;
      } else {
        inHunk = false;
      }
      continue;
    }
    if (!inHunk) continue;
    if (raw.startsWith("+")) {
      out.push(newLine);
      newLine += 1;
    } else if (raw.startsWith("-")) {
      // Deleted line: does not advance the new-file counter.
    } else {
      // Context line (or "\ No newline at end of file").
      if (!raw.startsWith("\\")) newLine += 1;
    }
  }
  return out;
}

/** Whether a unified diff is unusable for the diff view: missing or cut mid-hunk. */
export function isDiffUsable(diff: string, truncated?: boolean): boolean {
  if (truncated) return false;
  if (!diff.trim()) return false;
  if (diff.includes("…(truncated)")) return false;
  if (!diff.split("\n").some((l) => l.startsWith("@@"))) return false;
  return true;
}
