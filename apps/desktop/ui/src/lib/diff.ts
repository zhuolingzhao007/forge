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
