import type { FileItem, LiveRun, Report, RunMeta, TeamRunState, Usage, VerificationItem } from "../../types";
import { outcomeLabel } from "../../ui/format";

export type StepState = "done" | "active" | "pending" | "fail" | "skipped";
export type InspectorStep = { label: string; state: StepState };

export type InspectorInput = {
  teamRun: TeamRunState | null;
  live: LiveRun | null;
  busy: boolean;
  selectedRun: string | null;
  runMeta: RunMeta | null;
  turnsCount: number;
  report: Report | null;
  verification: VerificationItem[];
  files: FileItem[];
  usage: Usage | null;
};

export type InspectorModel = {
  files: FileItem[];
  steps: InspectorStep[];
  status: string;
  durationMs: number;
  toolCount: number;
  tokenCount: number;
  fileCount: number;
};

function collectFiles(tools: { name: string; arg: string; state: string }[]): FileItem[] {
  const out: FileItem[] = [];
  for (const t of tools) {
    if ((t.name === "write_file" || t.name === "edit_file") && t.state === "done") {
      const path = t.arg.split(" · ")[0];
      if (path && !out.some((f) => f.path === path)) out.push({ path, tool: t.name });
    }
  }
  return out;
}

function deriveFiles(input: InspectorInput): FileItem[] {
  const tr = input.teamRun;
  if (tr && !tr.running && input.files.length > 0) return input.files;
  if (tr) {
    const derived = collectFiles(tr.tasks.flatMap((task) => task.tools || []));
    if (derived.length > 0) return derived;
    if (!tr.running) return input.files;
  }
  const lv = input.live;
  if (lv) {
    const derived = collectFiles(lv.tools);
    if (derived.length > 0) return derived;
  }
  return input.files;
}

function latestVerification(input: InspectorInput): VerificationItem | null {
  if (input.teamRun && input.teamRun.verification) return input.teamRun.verification;
  const list = input.verification;
  return list.length > 0 ? list[list.length - 1] : null;
}

function verifyStep(v: VerificationItem | null, configured: boolean, waitingLabel: string): InspectorStep {
  if (!v) {
    return configured
      ? { label: waitingLabel, state: "pending" }
      : { label: "未配置验证", state: "skipped" };
  }
  if (v.outcome === "passed") return { label: `${v.level} 验证通过`, state: "done" };
  if (v.outcome === "failed") return { label: `${v.level} 验证失败`, state: "fail" };
  return { label: `${v.level} 验证${outcomeLabel(v.outcome)}`, state: "pending" };
}

function deriveSteps(input: InspectorInput, files: FileItem[]): InspectorStep[] {
  const tr = input.teamRun;
  if (tr) {
    const total = tr.tasks.length;
    const done = tr.tasks.filter((t) => t.status === "succeeded").length;
    const anyRunningTask = tr.tasks.some((t) => t.status === "running" || t.status === "verifying" || t.status === "waiting_approval");
    const filesCount = files.length;
    const taskStep: InspectorStep = {
      label: tr.running ? `团队执行中 (${done}/${total})` : `团队任务 ${done}/${total} 完成`,
      state: tr.running ? "active" : tr.status === "completed" ? "done" : tr.status === "failed" ? "fail" : "pending",
    };
    const modStep: InspectorStep = {
      label: filesCount > 0 ? `修改 ${filesCount} 个文件` : anyRunningTask ? "正在修改文件" : "修改文件",
      state: filesCount > 0 ? "done" : anyRunningTask ? "active" : "pending",
    };
    return [taskStep, modStep, verifyStep(latestVerification(input), tr.verifyLevel !== null, tr.running ? "等待运行验证" : "运行验证")];
  }

  const lv = input.live;
  const busy = input.busy;
  const hasRun = !!input.runMeta || input.turnsCount > 0;
  if (!hasRun && !busy) {
    return [
      { label: "探索相关代码", state: "pending" },
      { label: "修改文件", state: "pending" },
      { label: "运行验证", state: "pending" },
    ];
  }
  const tools = lv ? lv.tools : [];
  const runningTool = tools.find((t) => t.state === "running");
  const filesCount = files.length;
  const modifiedCell: StepState =
    filesCount > 0 ? "done" : busy && runningTool && (runningTool.name === "write_file" || runningTool.name === "edit_file") ? "active" : "pending";
  const knownTools = lv ? lv.tools.length : (input.report ? input.report.tool_calls : 0);
  const exploreState: StepState = busy
    ? knownTools === 0 && !lv?.text
      ? "active"
      : "done"
    : knownTools > 0 || input.files.length > 0
      ? "done"
      : input.runMeta?.status === "failed"
        ? "fail"
        : "pending";
  return [
    { label: busy && tools.length === 0 ? "正在理解任务与检查项目" : "探索相关代码", state: exploreState },
    { label: filesCount > 0 ? `修改 ${filesCount} 个文件` : modifiedCell === "active" ? "正在修改文件" : "修改文件", state: modifiedCell },
    verifyStep(latestVerification(input), true, busy ? "等待运行验证" : "运行验证"),
  ];
}

function deriveStatus(input: InspectorInput): string {
  const tr = input.teamRun;
  if (tr) {
    if (tr.running && tr.tasks.some((t) => (t.pendingApprovals || []).length > 0)) return "waiting_approval";
    return tr.status;
  }
  if (input.live && input.live.pendingApproval) return "waiting_approval";
  if (input.busy) return "executing";
  if (input.selectedRun) return input.runMeta?.status || "completed";
  return "idle";
}

function deriveDurationMs(input: InspectorInput): number {
  const tr = input.teamRun;
  if (tr) return tr.elapsedMs;
  const lv = input.live;
  if (lv) return lv.elapsedMs;
  if (input.report && input.report.wall_time_ms > 0) return input.report.wall_time_ms;
  const meta = input.runMeta;
  if (meta && meta.createdAt && meta.updatedAt) return Math.max(0, meta.updatedAt - meta.createdAt);
  return 0;
}

function deriveToolCount(input: InspectorInput): number {
  const tr = input.teamRun;
  if (tr) {
    const n = tr.tasks.reduce((sum, t) => sum + (t.tools ? t.tools.length : 0), 0);
    if (n > 0) return n;
    return input.report ? input.report.tool_calls : 0;
  }
  const lv = input.live;
  if (lv) return lv.tools.length;
  return input.report ? input.report.tool_calls : 0;
}

function deriveTokenCount(input: InspectorInput): number {
  const tr = input.teamRun;
  if (tr) return tr.tasks.reduce((sum, t) => sum + (t.usage ? t.usage.total : 0), 0);
  const lv = input.live;
  if (lv) return lv.usage.total;
  return input.usage ? input.usage.total : 0;
}

function deriveFileCount(input: InspectorInput, files: FileItem[]): number {
  const tr = input.teamRun;
  if (tr) {
    const n = files.length;
    return n > 0 ? n : (input.report ? input.report.files_changed : 0);
  }
  const lv = input.live;
  if (lv) return files.length;
  return input.report ? input.report.files_changed : files.length;
}

/** Pure view-model builder for the right-hand inspector panel. */
export function buildInspectorModel(input: InspectorInput): InspectorModel {
  const files = deriveFiles(input);
  return {
    files,
    steps: deriveSteps(input, files),
    status: deriveStatus(input),
    durationMs: deriveDurationMs(input),
    toolCount: deriveToolCount(input),
    tokenCount: deriveTokenCount(input),
    fileCount: deriveFileCount(input, files),
  };
}
