import { diffStats } from "../../lib/tools";
import type { ChatTurn, ChangeItem, FileItem, LiveRun, Report, RunMeta, RunPlan, TeamRunState, Usage, VerificationItem } from "../../types";
export type AcceptanceState = "done" | "active" | "fail" | "pending";
export type AcceptanceItem = { id: string; description: string; state: AcceptanceState };
export type FileRow = { path: string; tool: string; add: number; del: number };
export type ToolUsage = { name: string; count: number; failed: number };
export type ContextChip = { kind: "skill" | "codegraph"; name: string; count: number };
export type InspectorInput = {
  teamRun: TeamRunState | null;
  live: LiveRun | null;
  busy: boolean;
  selectedRun: string | null;
  runMeta: RunMeta | null;
  turns: ChatTurn[];
  teamChanges: ChangeItem[];
  report: Report | null;
  verification: VerificationItem[];
  files: FileItem[];
  usage: Usage | null;
  plan: RunPlan | null;
};
export type InspectorModel = {
  files: FileRow[];
  criteria: AcceptanceItem[];
  tools: ToolUsage[];
  contexts: ContextChip[];
  hasRun: boolean;
  durationMs: number;
  toolCount: number;
  tokenCount: number;
  costUsd: number;
  fileCount: number;
};
/** Tools that are engineering-context (codegraph) lookups rather than ordinary reads. */
const CODEGRAPH_TOOLS = new Set(["codegraph_context", "codegraph_impact", "engineering_context"]);
function collectFiles(tools: { name: string; arg: string; state: string }[]): FileItem[] {
  const out: FileItem[] = [];
  for (const t of tools) {
    if ((t.name === "write_file" || t.name === "edit_file" || t.name === "replace_symbol_body") && t.state === "done") {
      const path = t.arg.split(" · ")[0];
      if (path && !out.some((f) => f.path === path)) out.push({ path, tool: t.name });
    }
  }
  return out;
}
/** Union of files from every source, first-wins on path (a file created by write_file keeps its A badge). */
function mergeFileItems(lists: FileItem[][]): FileItem[] {
  const out: FileItem[] = [];
  for (const list of lists) {
    for (const f of list) {
      if (f.path && !out.some((x) => x.path === f.path)) out.push(f);
    }
  }
  return out;
}
function deriveFiles(input: InspectorInput): FileItem[] {
  const lists: FileItem[][] = [];
  const tr = input.teamRun;
  if (tr) {
    lists.push(collectFiles(tr.tasks.flatMap((task) => task.tools || [])));
  }
  for (const turn of input.turns) {
    if (turn.live) {
      const lv = input.live;
      if (lv) lists.push(collectFiles(lv.tools));
    } else {
      lists.push(turn.files || []);
    }
  }
  lists.push(input.files);
  return mergeFileItems(lists);
}
/** Files with their +/− line stats from the merged diff, when one is available. */
function deriveFileRows(input: InspectorInput, files: FileItem[]): FileRow[] {
  return files.map((f) => {
    let change: ChangeItem | null = null;
    // Last turn that touched the file matches what the review overlay shows.
    for (let i = input.turns.length - 1; i >= 0; i -= 1) {
      const hit = input.turns[i].changes.find((c) => c.path === f.path);
      if (hit) {
        change = hit;
        break;
      }
    }
    if (!change) change = input.teamChanges.find((c) => c.path === f.path) || null;
    const stats = change ? diffStats(change.diff) : { add: 0, del: 0 };
    return { path: f.path, tool: f.tool, add: stats.add, del: stats.del };
  });
}
/** Tool call counts by tool name across the task (turns, live run and team tasks). */
function deriveToolUsage(input: InspectorInput): ToolUsage[] {
  const map = new Map<string, ToolUsage>();
  const add = (name: string, state: string) => {
    if (!name) return;
    const row = map.get(name) || { name, count: 0, failed: 0 };
    row.count += 1;
    if (state === "failed") row.failed += 1;
    map.set(name, row);
  };
  for (const turn of input.turns) {
    if (turn.live) {
      const lv = input.live;
      if (lv) for (const t of lv.tools) add(t.name, t.state);
      continue;
    }
    for (const t of turn.tools) add(t.name, t.state);
  }
  const tr = input.teamRun;
  if (tr) {
    for (const task of tr.tasks) {
      for (const t of task.tools || []) add(t.name, t.state);
    }
  }
  return Array.from(map.values()).sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
}
/** Skills enabled for the task plus codegraph tools actually called. */
function deriveContexts(input: InspectorInput, tools: ToolUsage[]): ContextChip[] {
  const skills: string[] = [];
  const pushSkill = (name: string) => {
    if (name && !skills.includes(name)) skills.push(name);
  };
  for (const turn of input.turns) {
    for (const s of turn.skills || []) pushSkill(s);
  }
  const tr = input.teamRun;
  if (tr) {
    for (const task of tr.plan?.tasks || []) {
      for (const s of task.skills || []) pushSkill(s);
    }
  }
  const chips: ContextChip[] = skills.map((name) => ({ kind: "skill", name, count: 0 }));
  for (const t of tools) {
    if (CODEGRAPH_TOOLS.has(t.name)) chips.push({ kind: "codegraph", name: t.name, count: t.count });
  }
  return chips;
}
/** Acceptance criteria from the team plan (per-task status) or chat plan (final verification). */
function deriveCriteria(input: InspectorInput): AcceptanceItem[] {
  const tr = input.teamRun;
  if (tr) {
    const criteria = tr.plan?.acceptanceCriteria || [];
    return criteria.map((c) => {
      const tasks = tr.tasks.filter((t) => (t.acceptanceIds || []).includes(c.id));
      let state: AcceptanceState = "pending";
      if (tasks.length > 0) {
        if (tasks.some((t) => t.status === "failed" || t.status === "blocked" || t.status === "cancelled")) state = "fail";
        else if (tasks.every((t) => t.status === "succeeded")) state = "done";
        else if (tasks.some((t) => t.status === "running" || t.status === "verifying" || t.status === "waiting_approval")) state = "active";
      }
      return { id: c.id, description: c.description, state };
    });
  }
  const criteria = input.plan?.plan?.acceptanceCriteria || [];
  if (criteria.length === 0) return [];
  const v = input.verification.length > 0 ? input.verification[input.verification.length - 1] : null;
  const state: AcceptanceState =
    v && v.outcome === "passed" ? "done" : v && v.outcome === "failed" ? "fail" : input.busy ? "active" : "pending";
  return criteria.map((c) => ({ id: c.id, description: c.description, state }));
}
/** Task-wide totals across every turn of the thread, plus the live/team run when present. */
function deriveTotals(input: InspectorInput): { durationMs: number; toolCount: number; tokenCount: number; costUsd: number } {
  let durationMs = 0;
  let toolCount = 0;
  let tokenCount = 0;
  let costUsd = 0;
  for (const turn of input.turns) {
    if (turn.live) {
      const lv = input.live;
      if (lv) {
        durationMs += lv.elapsedMs;
        toolCount += lv.tools.length;
        tokenCount += lv.usage ? lv.usage.total : 0;
        costUsd += lv.usage ? lv.usage.costUsd : 0;
      }
      continue;
    }
    durationMs += turn.elapsedMs || 0;
    toolCount += turn.tools.length;
    tokenCount += turn.usage ? turn.usage.total : 0;
    costUsd += turn.usage ? turn.usage.costUsd : 0;
  }
  const tr = input.teamRun;
  if (tr) {
    durationMs += tr.elapsedMs || 0;
    for (const task of tr.tasks) {
      toolCount += task.tools ? task.tools.length : 0;
      tokenCount += task.usage ? task.usage.total : 0;
      costUsd += task.usage ? task.usage.costUsd : 0;
    }
  }
  if (input.turns.length === 0 && !tr) {
    if (input.report) {
      durationMs = input.report.wall_time_ms;
      toolCount = input.report.tool_calls;
    }
    if (input.usage) {
      tokenCount = input.usage.total;
      costUsd = input.usage.costUsd;
    }
  }
  return { durationMs, toolCount, tokenCount, costUsd };
}
/** Pure view-model builder for the right-hand task overview panel. */
export function buildInspectorModel(input: InspectorInput): InspectorModel {
  const files = deriveFiles(input);
  const totals = deriveTotals(input);
  const tools = deriveToolUsage(input);
  const hasRun = input.turns.length > 0 || !!input.live || !!input.teamRun || !!input.runMeta || files.length > 0;
  const fileCount = files.length > 0 ? files.length : (input.report ? input.report.files_changed : 0);
  return {
    files: deriveFileRows(input, files),
    criteria: deriveCriteria(input),
    tools,
    contexts: deriveContexts(input, tools),
    hasRun,
    durationMs: totals.durationMs,
    toolCount: totals.toolCount,
    tokenCount: totals.tokenCount,
    costUsd: totals.costUsd,
    fileCount,
  };
}
