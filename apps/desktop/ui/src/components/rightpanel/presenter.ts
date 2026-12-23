import { diffStats } from "../../lib/tools";
import type {
  ChatTurn,
  ChangeItem,
  FileItem,
  LiveRun,
  Report,
  RunMeta,
  RunPlan,
  TeamRunState,
  Usage,
  VerificationItem,
} from "../../types";

export type AcceptanceState = "done" | "active" | "fail" | "pending";
export type AcceptanceItem = { id: string; description: string; state: AcceptanceState };
export type FileRow = { path: string; tool: string; add: number; del: number };
export type AttentionKind =
  | "approval"
  | "question"
  | "plan"
  | "interrupted"
  | "failed_tools"
  | "verification_failed"
  | "unverified";
export type AttentionItem = { kind: AttentionKind; label: string; detail?: string };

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
  attention: AttentionItem[];
  hasRun: boolean;
  status: string;
  title: string;
  roundCount: number;
  verificationOutcome: string | null;
  verificationLevel: string | null;
  durationMs: number;
  toolCount: number;
  tokenCount: number;
  costUsd: number;
  fileCount: number;
};

const INTERRUPTED_STATUSES = ["executing", "verifying", "recovering", "paused", "created"];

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

function toolStates(input: InspectorInput): { name: string; state: string }[] {
  const out: { name: string; state: string }[] = [];
  for (const turn of input.turns) {
    if (turn.live) {
      if (input.live) for (const t of input.live.tools) out.push({ name: t.name, state: t.state });
      continue;
    }
    for (const t of turn.tools) out.push({ name: t.name, state: t.state });
  }
  if (input.teamRun) {
    for (const task of input.teamRun.tasks) {
      for (const t of task.tools || []) out.push({ name: t.name, state: t.state });
    }
  }
  return out;
}

function lastVerificationOf(input: InspectorInput): VerificationItem | null {
  return input.verification.length > 0 ? input.verification[input.verification.length - 1] : null;
}

function deriveStatus(input: InspectorInput): string {
  if (input.live && input.live.running) return "running";
  if (input.runMeta && input.runMeta.status) return input.runMeta.status;
  if (input.teamRun) return input.teamRun.status || "running";
  return input.turns.length > 0 ? "completed" : "idle";
}

function deriveTitle(input: InspectorInput): string {
  return input.runMeta?.request || input.teamRun?.objective || input.turns[0]?.prompt || "";
}

/** Things that need a person's attention now: pending prompts, failures, interrupted runs. */
function deriveAttention(input: InspectorInput, files: FileRow[], status: string): AttentionItem[] {
  const out: AttentionItem[] = [];
  const live = input.live;
  if (live?.pendingApproval) {
    const approval = live.pendingApproval;
    out.push({
      kind: "approval",
      label: `等待审批：${approval.tool}${approval.path ? " · " + approval.path : ""}`,
      detail: approval.summary || undefined,
    });
  }
  if (live?.pendingQuestion) {
    out.push({ kind: "question", label: "等待你的回答", detail: live.pendingQuestion.question || undefined });
  }
  if (live?.pendingPlan) {
    out.push({ kind: "plan", label: "计划等待批准", detail: live.pendingPlan.plan.objective || undefined });
  }
  for (const task of input.teamRun?.tasks || []) {
    if (task.pendingQuestion) {
      out.push({
        kind: "question",
        label: `等待你的回答（${task.localId}）`,
        detail: task.pendingQuestion.question || undefined,
      });
    }
  }
  const interrupted =
    !input.busy &&
    !input.teamRun &&
    input.runMeta !== null &&
    INTERRUPTED_STATUSES.includes(input.runMeta.status) &&
    !(live && live.running);
  if (interrupted) {
    out.push({ kind: "interrupted", label: "上次运行被中断", detail: "可以继续完成原任务" });
  }
  const lastVerification = lastVerificationOf(input);
  if (lastVerification && (lastVerification.outcome === "failed" || lastVerification.outcome === "blocked")) {
    out.push({
      kind: "verification_failed",
      label: `验证未通过（${lastVerification.level}）`,
      detail: lastVerification.outcome,
    });
  }
  const failedTools = toolStates(input).filter((t) => t.state === "failed");
  if (failedTools.length > 0) {
    out.push({
      kind: "failed_tools",
      label: `${failedTools.length} 个工具调用失败`,
      detail: failedTools[0].name,
    });
  }
  if (
    !lastVerification &&
    files.length > 0 &&
    !input.busy &&
    !(live && live.running) &&
    status === "completed"
  ) {
    out.push({ kind: "unverified", label: `已修改 ${files.length} 个文件，尚未验证` });
  }
  return out;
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
        else if (
          tasks.some(
            (t) =>
              t.status === "running" ||
              t.status === "verifying" ||
              t.status === "waiting_approval" ||
              t.status === "waiting_question" ||
              !!t.pendingQuestion,
          )
        )
          state = "active";
      }
      return { id: c.id, description: c.description, state };
    });
  }
  const criteria = input.plan?.plan?.acceptanceCriteria || [];
  if (criteria.length === 0) return [];
  const v = lastVerificationOf(input);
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

/** Pure view-model builder for the chat/team right-hand task cockpit. */
export function buildInspectorModel(input: InspectorInput): InspectorModel {
  const files = deriveFiles(input);
  const totals = deriveTotals(input);
  const status = deriveStatus(input);
  const lastVerification = lastVerificationOf(input);
  const fileRows = deriveFileRows(input, files);
  const fileCount = files.length > 0 ? files.length : (input.report ? input.report.files_changed : 0);
  return {
    files: fileRows,
    criteria: deriveCriteria(input),
    attention: deriveAttention(input, fileRows, status),
    hasRun: input.turns.length > 0 || !!input.live || !!input.teamRun || !!input.runMeta || files.length > 0,
    status,
    title: deriveTitle(input),
    roundCount: input.turns.length,
    verificationOutcome: lastVerification ? lastVerification.outcome : null,
    verificationLevel: lastVerification ? lastVerification.level : null,
    durationMs: totals.durationMs,
    toolCount: totals.toolCount,
    tokenCount: totals.tokenCount,
    costUsd: totals.costUsd,
    fileCount,
  };
}
