import type {
  ChatBlock,
  MissionAttempt,
  MissionAttemptVerification,
  MissionDetail,
  MissionGate,
  MissionInboxItem,
  MissionTask,
  MissionTraceItem,
  UiTool,
} from "../types";

/** Tasks from the current plan, excluding replaced or rolled-back ones. */
export function activeTasks(mission: MissionDetail): MissionTask[] {
  return mission.tasks.filter((t) => t.status !== "stale" && t.status !== "superseded");
}

/** Latest gate per (stage, name) from the current iteration, ignoring stale gates. */
export function currentGates(mission: MissionDetail): MissionGate[] {
  const stages = new Map(mission.stages.map((s) => [s.id, s.iteration]));
  const list = mission.gates.filter((g) => {
    if (g.status === "stale") return false;
    const m = /:i(\d+):/.exec(g.id);
    if (!m) return true;
    const iter = Number(m[1]);
    const current = stages.get(g.stageId);
    return current === undefined || iter >= current;
  });
  const byKey = new Map<string, MissionGate>();
  for (const g of list) {
    const key = `${g.stageId}:${g.name}`;
    const prev = byKey.get(key);
    if (!prev || gateOrder(g) >= gateOrder(prev)) byKey.set(key, g);
  }
  return Array.from(byKey.values());
}

function gateOrder(g: MissionGate): number {
  if (g.status === "passed" || g.status === "skipped") return 3;
  if (g.status === "waiting_human" || g.status === "waiting_review" || g.status === "pending") return 2;
  if (g.status === "failed") return 1;
  return 0;
}

export type ConfirmMode = "auto" | "key" | "strict";

export function confirmModeOf(mission: MissionDetail | null, fallback: ConfirmMode = "key"): ConfirmMode {
  const raw = mission && typeof mission.policy?.confirmMode === "string" ? mission.policy.confirmMode : "";
  return raw === "auto" || raw === "strict" || raw === "key" ? raw : fallback;
}

export function confirmModeLabel(mode: string): string {
  if (mode === "auto") return "全自动执行";
  if (mode === "strict") return "逐步确认";
  return "关键节点确认";
}

export function autonomyForMode(mode: ConfirmMode): number {
  return mode === "auto" ? 3 : mode === "strict" ? 0 : 1;
}

export function mergedTasks(tasks: MissionTask[]): MissionTask[] {
  return tasks.filter((t) => t.status === "merged");
}

export function progressText(mission: MissionDetail): string {
  const tasks = activeTasks(mission);
  const done = mergedTasks(tasks).length;
  if (mission.status === "draft") return "草稿：确认目标后即可启动，规划成员会拆分任务";
  if (mission.status === "paused") return `已暂停${mission.pauseReason ? `（${mission.pauseReason}）` : ""}`;
  if (mission.status === "cancelled") return "已取消";
  if (mission.status === "completed") {
    return tasks.length > 0 ? `已完成 · 交付 ${tasks.length} 个任务全部合并` : "已完成";
  }
  if (mission.status === "failed") return "执行中断或失败";
  if (mission.status === "running") {
    if (mission.pendingFollowup) return "正在理解你的新需求并规划增量任务";
    const open = openInboxItems(mission);
    if (open.length > 0) return `等你确认 ${open.length} 项`;
    const activeStage = mission.stages.find((s) => s.status === "running" || s.status === "gating");
    if (activeStage?.kind === "plan") return "正在分析项目并规划任务";
    if (activeStage?.kind === "deliver") return "正在整理交付结果";
    if (tasks.length > 0) return `成员并行执行中 · 已完成 ${done}/${tasks.length}`;
    return "执行中";
  }
  return mission.status;
}

export function openInboxItems(mission: MissionDetail): MissionInboxItem[] {
  return mission.inbox.filter((i) => {
    if (i.status !== "open") return false;
    if (i.kind === "tool_approval") return true;
    if (!i.payload || typeof i.payload !== "object") return false;
    const p = i.payload as Record<string, unknown>;
    return !!(p.gateId || p.proposalId);
  });
}

export function latestAttemptForTask(attempts: MissionAttempt[], taskId: string): MissionAttempt | undefined {
  const list = attempts.filter((a) => a.taskId === taskId && a.status !== "stale");
  return list[list.length - 1];
}

/** Latest non-superseded attempt for a task (including recently submitted/accepted). */
export function displayAttemptForTask(attempts: MissionAttempt[], taskId: string): MissionAttempt | undefined {
  const list = attempts.filter((a) => a.taskId === taskId && a.status !== "stale" && a.status !== "aborted");
  if (list.length > 0) return list[list.length - 1];
  return latestAttemptForTask(attempts, taskId);
}

export type TraceStep =
  | { kind: "text"; key: string; text: string; ts: number }
  | { kind: "tools"; key: string; tools: UiTool[]; ts: number }
  | { kind: "status"; key: string; text: string; ts: number }
  | { kind: "steer"; key: string; text: string; ts: number };

/**
 * Turns raw mission trace rows (700ms text flushes, tool starts, status notes) into
 * readable chronological steps: adjacent text fragments merge into whole sentences,
 * adjacent tools group into a single compact list, and status rows stay one line each.
 */
export function traceToSteps(trace: MissionTraceItem[], attemptIdPrefix?: string, attemptFinished = true): TraceStep[] {
  const items = trace.filter((t) => !attemptIdPrefix || t.attemptId.startsWith(attemptIdPrefix));
  const lastToolByAttempt = new Map<string, number>();
  for (const t of items) {
    if (t.kind === "tool") lastToolByAttempt.set(t.attemptId, t.id);
  }
  const out: TraceStep[] = [];
  for (const t of items) {
    const text = (t.text || "").trim();
    if (!text && t.kind !== "tool") continue;
    if (t.attemptId.startsWith("planner:") && t.kind === "text") {
      // Planner JSON streaming is internal; the structured task list below shows the plan.
      continue;
    }
    if (t.kind === "text") {
      const last = out[out.length - 1];
      if (last && last.kind === "text" && t.ts - last.ts < 15_000) {
        const prev = last.text;
        const needsSpace = /[A-Za-z0-9`]$/.test(prev) && /^[A-Za-z0-9]/.test(text);
        last.text = prev + (needsSpace ? " " : "") + text;
        last.ts = t.ts;
      } else {
        out.push({ kind: "text", key: `txt-${t.id}`, text, ts: t.ts });
      }
    } else if (t.kind === "tool") {
      const tool: UiTool = {
        key: String(t.id),
        name: t.tool || "tool",
        arg: text,
        path: "",
        state:
          attemptFinished || lastToolByAttempt.get(t.attemptId) !== t.id
            ? "done"
            : "running",
        durationMs: 0,
        output: "",
        diff: "",
        error: "",
      };
      const last = out[out.length - 1];
      if (last && last.kind === "tools") last.tools.push(tool);
      else out.push({ kind: "tools", key: `tools-${t.id}`, tools: [tool], ts: t.ts });
    } else if (t.kind === "steer") {
      out.push({ kind: "steer", key: `st-${t.id}`, text: text.replace(/^↳\s*/, ""), ts: t.ts });
    } else {
      out.push({ kind: "status", key: `st-${t.id}`, text, ts: t.ts });
    }
  }
  return out;
}

export function stepsToChatBlocks(steps: TraceStep[]): ChatBlock[] {
  return steps
    .map((s): ChatBlock | null => {
      if (s.kind === "text") return { kind: "text", text: s.text };
      if (s.kind === "tools") return { kind: "tools", tools: s.tools };
      return null;
    })
    .filter((b): b is ChatBlock => b !== null);
}

/** Live one-line action for a running task based on its latest trace rows. */
export function currentActivity(attemptId: string | undefined, trace: MissionTraceItem[]): string {
  if (!attemptId) return "";
  for (let i = trace.length - 1; i >= 0; i -= 1) {
    const t = trace[i];
    if (t.attemptId !== attemptId) continue;
    if (t.kind === "tool") {
      const arg = (t.text || "").replace(/^\{\s*|"path":\s*|"\}|\}$/g, "").slice(0, 48);
      return `${t.tool || "工具"}${arg && arg !== "{}" ? ` · ${arg}` : ""}`;
    }
    if (t.kind === "steer") return t.text.slice(0, 60);
    if (t.kind === "status" && !t.text.includes("开始执行任务")) return t.text;
  }
  return "正在处理…";
}

export function taskSummary(task: MissionTask, attempt: MissionAttempt | undefined): string {
  if (task.status === "merged") {
    const s = (attempt?.summary || "").trim().replace(/\s+/g, " ");
    return s ? (s.length > 120 ? s.slice(0, 119) + "…" : s) : "已完成并合并";
  }
  if (task.status === "running" || task.status === "verifying") return "";
  if (task.status === "blocked") return task.card.dependsOn.length > 0 ? `等待前置 ${task.card.dependsOn.join(", ")}` : "等待前置完成";
  if (task.status === "ready") return "已就绪，等待空闲成员";
  return "";
}

export function changedFilesOf(attempts: MissionAttempt[], tasks: MissionTask[]): string[] {
  const files: string[] = [];
  const push = (p: string) => {
    const clean = p.trim();
    if (clean && !files.includes(clean)) files.push(clean);
  };
  for (const t of tasks) {
    if (t.status !== "merged") continue;
    for (const f of t.card.writeScope || []) push(f);
  }
  for (const a of attempts) {
    if (a.status !== "accepted" && a.status !== "submitted") continue;
    for (const f of a.changedFiles || []) push(f);
  }
  return files;
}

export type WorkerEntry = {
  key: string;
  task: MissionTask;
  attempt?: MissionAttempt;
  steps: TraceStep[];
};

export type TeamSegment =
  | { kind: "divider"; key: string; label: string; ts: number }
  | { kind: "user"; key: string; text: string; ts: number; meta?: string }
  | { kind: "planner"; key: string; ts: number; running: boolean; steps: TraceStep[] }
  | { kind: "workers"; key: string; title: string; sub: string; ts: number; entries: WorkerEntry[] }
  | { kind: "note"; key: string; text: string; ts: number };

export function verificationChipLabel(
  v: MissionAttemptVerification | null | undefined,
): string {
  if (!v) return "";
  if (v.skipped) return `${v.level} 验证跳过`;
  return v.passed ? `${v.level} 验证通过` : `${v.level} 验证未通过`;
}

export function verificationChipTone(
  v: MissionAttemptVerification | null | undefined,
): "success" | "danger" | "default" {
  if (!v || v.skipped) return "default";
  return v.passed ? "success" : "danger";
}

export function formatVerifyDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "";
  if (ms < 1000) return `${Math.round(ms)}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

export function formatCostUsd(cost: number): string {
  if (!cost || cost <= 0) return "";
  if (cost < 0.01) return `$${cost.toFixed(4)}`;
  return `$${cost.toFixed(2)}`;
}

export function formatTokens(n: number): string {
  if (!n) return "";
  if (n >= 10_000) return `${(n / 10_000).toFixed(1)} 万 tokens`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k tokens`;
  return `${n} tokens`;
}

/**
 * Builds a readable chronological narrative for a mission from its real events:
 *  - user messages are placed at their true chronological positions
 *  - planner runs show compact tool activity (never raw streaming JSON)
 *  - worker executions are grouped into parallel task cards, tagged with summaries and files
 */
export function buildTeamSegments(
  mission: MissionDetail,
  trace: MissionTraceItem[],
  detailTraceByAttempt: Record<string, UiTool[]>,
): TeamSegment[] {
  const out: TeamSegment[] = [];
  const msgs = (mission.messages || []).slice().sort((a, b) => a.ts - b.ts);
  const activeT = activeTasks(mission);

  // Group worker attempts into rounds separated by follow-up messages.
  const attemptsByRound: { label?: string; ts: number; msgIdx: number; list: MissionAttempt[] }[] = [];
  const nonPlannerAttempts = mission.attempts.filter((a) => a.taskId && a.role !== "planner");

  // Compute start times from trace if attempt.startedAt is absent (older persisted states).
  const startedInTrace = new Map<string, number>();
  for (const t of trace) {
    if (!startedInTrace.has(t.attemptId) && t.kind === "status" && t.text.includes("开始执行任务")) {
      startedInTrace.set(t.attemptId, t.ts);
    }
  }
  const attemptStart = (a: MissionAttempt) => a.startedAt || startedInTrace.get(a.id) || 0;

  for (let i = 0; i < msgs.length; i += 1) {
    const m = msgs[i];
    const related = nonPlannerAttempts.filter((a) => {
      const st = attemptStart(a);
      if (!st) return i === msgs.length - 1;
      if (st < m.ts) return false;
      const nextMsg = msgs[i + 1];
      return !nextMsg || st < nextMsg.ts;
    });
    if (related.length > 0) attemptsByRound.push({ ts: m.ts, msgIdx: i, list: related });
  }
  // Attempts before the first message (or when no messages exist).
  const groupedIds = new Set(attemptsByRound.flatMap((r) => r.list.map((a) => a.id)));
  const initialAttempts = nonPlannerAttempts.filter((a) => !groupedIds.has(a.id));
  const groups: { msgIdx: number; list: MissionAttempt[] }[] = [];
  if (initialAttempts.length > 0) groups.push({ msgIdx: -1, list: initialAttempts });
  for (const r of attemptsByRound) groups.push({ msgIdx: r.msgIdx, list: r.list });
  groups.sort((a, b) => a.msgIdx - b.msgIdx);

  // Initial user message always on top.
  out.push({
    kind: "user",
    key: "objective",
    text: mission.objective,
    ts: mission.createdAt,
  });

  // Planner trace summary.
  const plannerSteps = traceToSteps(trace, "planner:", true);
  const planRunning = mission.status === "running" && mission.stages.some((s) => s.kind === "plan" && (s.status === "running" || s.status === "gating")) && activeT.length === 0;
  if (plannerSteps.length > 0 || planRunning) {
    out.push({
      kind: "planner",
      key: "planner-main",
      ts: mission.createdAt,
      running: planRunning,
      steps: plannerSteps,
    });
  }

  for (const g of groups) {
    if (g.msgIdx >= 0 && msgs[g.msgIdx]) {
      const msg = msgs[g.msgIdx];
      out.push({
        kind: "user",
        key: `msg-${g.msgIdx}-${msg.ts}`,
        text: msg.text,
        ts: msg.ts,
      });
    }
    const allDone = g.list.every((a) => a.status === "accepted" || a.status === "rejected");
    const anyRunning = g.list.some((a) => a.status === "running" || a.status === "queued" || a.status === "submitted" || a.status === "takeover");
    // Deduplicate attempts per task (keep latest), merging older retry summaries in.
    const byTask = new Map<string, MissionAttempt>();
    for (const a of g.list) {
      byTask.set(a.taskId as string, a);
    }
    const latest = Array.from(byTask.values());
    const entries: WorkerEntry[] = latest.map((a) => {
      const task =
        mission.tasks.find((t) => t.id === a.taskId) ||
        ({
          id: a.taskId as string,
          planVersion: 1,
          status: a.status,
          risk: "low",
          verifyLevel: 2,
          attempts: 1,
          branch: null,
          est: {},
          card: {
            id: a.taskId as string,
            objective: a.id,
            kind: "feature",
            acIds: [],
            dependsOn: [],
            readScope: [],
            writeScope: [],
            contracts: {},
            risk: "low",
            verifyLevel: 2,
            profile: "worker",
            est: {},
          },
        } as MissionTask);
      let steps = traceToSteps(trace, a.id, a.status !== "running" && a.status !== "queued" && a.status !== "takeover");
      const fullTools = detailTraceByAttempt[a.id];
      if (fullTools) {
        steps = replaceToolsWithFull(steps, fullTools);
      }
      return { key: a.id, task, attempt: a, steps };
    });

    out.push({
      kind: "workers",
      key: `round-${g.msgIdx}-${g.list[0]?.id || "r"}`,
      title: g.msgIdx < 0 ? "执行阶段" : "增量执行",
      sub: allDone
        ? `${entries.length} 个成员全部完成`
        : `${entries.length} 个成员并行 · 已完成 ${entries.filter((e) => e.attempt?.status === "accepted").length}/${entries.length}`,
      ts: g.msgIdx >= 0 ? msgs[g.msgIdx].ts : mission.createdAt,
      entries,
    });
    void anyRunning;
  }

  // Follow-up messages that did not spawn attempts yet (e.g. running steers or just sent).
  msgs.forEach((m, idx) => {
    const hasGroup = groups.some((g) => g.msgIdx === idx);
    if (hasGroup) return;
    out.push({
      kind: "user",
      key: `msg-${idx}-${m.ts}`,
      text: m.text,
      ts: m.ts,
      meta: mission.status === "running" ? "已发送补充指令" : "已发送",
    });
  });

  const planGateWaiting = mission.gates.some((g) => g.name === "plan_approval" && g.status === "waiting_human");
  if (planGateWaiting) return out;
  const shownTaskIds = new Set<string>();
  for (const g of groups) for (const a of g.list) shownTaskIds.add(a.taskId as string);
  const unstarted = activeT.filter((t) => !shownTaskIds.has(t.id));
  if (unstarted.length > 0) {
    const entries: WorkerEntry[] = unstarted.map((task) => ({
      key: task.id + ":planned",
      task,
      steps: [],
    }));
    out.push({
      kind: "workers",
      key: "planned-tasks",
      title: mission.status === "draft" ? "待执行计划" : "当前任务",
      sub: `${unstarted.length} 个任务待执行`,
      ts: mission.createdAt,
      entries,
    });
  }
  return out;
}

function replaceToolsWithFull(steps: TraceStep[], tools: UiTool[]): TraceStep[] {
  let cursor = 0;
  return steps.map((s) => {
    if (s.kind !== "tools") return s;
    const next = tools.slice(cursor, cursor + s.tools.length);
    cursor += s.tools.length;
    return next.length > 0 ? { ...s, tools: next } : s;
  });
}
