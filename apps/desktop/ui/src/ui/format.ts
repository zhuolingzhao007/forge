import { findModel } from "../lib/models";
import { THINKING_LEVELS } from "../lib/options";
import { t } from "../i18n";
import type { MissionAttention, ModelInfo } from "../types";

export function graphFreshnessLabel(freshness?: string): string {
  switch (freshness) {
    case "current": return t("status.upToDate");
    case "updating": return t("status.updating");
    case "partially_stale": return t("status.partiallyStale");
    case "stale": return t("status.stale");
    default: return t("verify.revisionUnverified");
  }
}

export function relativeTime(ts: number): string {
  const diff = Math.max(0, Date.now() - ts);
  const min = Math.floor(diff / 60000);
  if (min < 1) return t("time.justNow");
  if (min < 60) return t("time.minutesAgo", { n: min });
  const hours = Math.floor(min / 60);
  if (hours < 24) return t("time.hoursAgo", { n: hours });
  const days = Math.floor(hours / 24);
  return t("time.daysAgo", { n: days });
}

export function formatDuration(ms: number): string {
  if (!ms || ms <= 0) return "—";
  if (ms < 1000) return `${Math.round(ms)}ms`;
  if (ms < 60000) return `${(ms / 1000).toFixed(1)}s`;
  const min = Math.floor(ms / 60000);
  const sec = Math.round((ms % 60000) / 1000);
  return `${min}m ${sec}s`;
}

export function formatTokens(n: number): string {
  if (!n || n <= 0) return "—";
  if (n < 1000) return String(n);
  if (n < 1_000_000) return `${(n / 1000).toFixed(1)}K`;
  return `${(n / 1_000_000).toFixed(2)}M`;
}

export function formatCost(usd: number): string {
  if (!usd || usd <= 0) return "—";
  if (usd < 0.01) return `$${usd.toFixed(4)}`;
  return `$${usd.toFixed(2)}`;
}

export function formatBytes(n: number): string {
  if (!n || n <= 0) return "0 B";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(n < 10240 ? 1 : 0)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

type MissionPhase = { status: string; attention?: MissionAttention | null };

/** Mission wording everywhere: what the user has to do wins over "running". */
export function missionStatusLabel(m: MissionPhase): string {
  if (m.attention === "failure") return t("status.needsAttention");
  if (m.attention === "approval") return t("status.awaitingConfirmationApproval");
  return statusLabel(m.status);
}

export function missionStatusTone(m: MissionPhase): ReturnType<typeof statusTone> {
  if (m.attention === "failure") return "danger";
  if (m.attention === "approval") return "warning";
  return statusTone(m.status);
}

export function statusLabel(status: string): string {
  switch (status) {
    case "completed": return t("status.completed");
    case "failed": return t("status.failedTitle");
    case "cancelled": return t("status.cancelled");
    case "executing":
    case "running": return t("status.runningTitle");
    case "exploring": return t("status.exploring");
    case "planning": return t("status.planningLabel");
    case "verifying": return t("status.verifyingLabel");
    case "integrating": return t("status.integrating");
    case "reviewing": return t("status.reviewingLabel");
    case "paused": return t("status.paused");
    case "recovering": return t("status.recovering");
    case "waiting_approval": return t("status.awaitingApprovalPending");
    case "created": return t("status.waiting");
    case "interrupted": return t("status.interrupted");
    case "draft": return t("status.draft");
    case "pending": return t("status.pendingTitle");
    case "gating": return t("status.gateChecking");
    case "passed": return t("status.passedTitle");
    case "skipped": return t("status.skipped");
    case "ready": return t("status.ready");
    case "blocked": return t("status.waitingDependenciesLabel");
    case "merged": return t("status.merged");
    case "stale": return t("status.stale");
    case "superseded": return t("status.superseded");
    case "queued": return t("status.queued");
    case "submitted": return t("status.committed");
    case "accepted": return t("status.accepted");
    case "rejected": return t("status.rejected");
    case "aborted": return t("status.aborted");
    case "takeover": return t("status.takingOver");
    case "waiting_human": return t("status.awaitingConfirmationLabel");
    case "waiting_review": return t("status.awaitingReview");
    case "judged": return t("status.judged");
    case "open": return t("status.pendingLabel");
    case "answered": return t("status.handled");
    case "planning": return t("status.planningLabel");
    default: return status || t("status.ready");
  }
}

export function statusTone(status: string): "success" | "danger" | "warning" | "accent" | "default" {
  if (status === "completed") return "success";
  if (status === "failed") return "danger";
  if (["executing", "running", "verifying", "exploring", "planning", "integrating", "reviewing"].includes(status)) return "accent";
  if (["cancelled", "paused", "recovering", "waiting_approval", "created", "draft", "pending", "blocked", "waiting_human", "waiting_review", "open", "queued", "stale"].includes(status)) return "warning";
  if (["merged", "accepted", "passed", "answered"].includes(status)) return "success";
  if (["rejected", "aborted", "superseded"].includes(status)) return "danger";
  if (["gating", "ready", "submitted", "takeover", "judging", "planning"].includes(status)) return "accent";
  return "default";
}

export function outcomeLabel(outcome: string): string {
  switch (outcome) {
    case "passed": return t("status.passedLabel");
    case "failed": return t("status.failedTitle");
    case "inconclusive": return t("status.inconclusiveTitle");
    case "blocked": return t("status.blockedTitle");
    case "cancelled": return t("status.cancelled");
    case "not_run": return t("status.notRunTitle");
    default: return outcome;
  }
}

export function toolLabel(name: string): string {
  switch (name) {
    case "read_file":
    case "read_files":
    case "read_ranges":
    case "inspect_file":
      return t("common.read");
    case "write_file":
      return t("common.write");
    case "edit_file":
    case "replace_symbol_body":
      return t("action.editTitle");
    case "search_code":
      return t("action.search");
    case "list_files":
      return t("common.list");
    case "run_command":
      return t("action.runCommand");
    case "query_json":
      return t("action.queryJson");
    case "get_file_outline":
    case "read_symbols":
    case "get_public_api":
      return t("action.viewSymbols");
    case "read_reference":
      return t("action.readReference");
    case "codegraph_context":
    case "codegraph_impact":
    case "engineering_context":
      return t("graph.title");
    case "submit_plan":
      return t("action.submitPlan");
    case "submit_result":
      return t("action.submitResult");
    case "get_project_info":
      return t("project.infoTitle");
    case "ctx_execute":
      return t("action.runScript");
    case "ctx_batch":
      return t("common.batchCommands");
    case "ctx_index":
      return t("action.buildIndex");
    case "ctx_search":
      return t("settings.searchIndex");
    case "ctx_stats":
      return t("settings.indexStats");
    case "ctx_purge":
      return t("action.purgeIndex");
    default:
      return "";
  }
}

export function toolIcon(name: string): string {
  switch (name) {
    case "search_code": return "search";
    case "read_file": return "file";
    case "list_files": return "list";
    case "write_file":
    case "edit_file": return "square-pen";
    case "run_command": return "terminal";
    case "submit_plan": return "list";
    case "submit_result": return "circle-check";
    case "get_project_info": return "folder";
    case "ctx_index":
    case "ctx_search":
    case "ctx_stats":
    case "ctx_purge": return "database";
    case "ctx_execute":
    case "ctx_batch": return "terminal";
    default: return "terminal";
  }
}

export function kindLabel(kind: string): string {
  switch (kind) {
    case "fact": return t("knowledge.factLabel");
    case "convention": return t("knowledge.conventionLabel");
    case "pitfall": return t("knowledge.pitfallLabel");
    case "note": return t("common.note");
    default: return kind;
  }
}

export function projectPathLabel(root: string): string {
  return root.startsWith("forge:detached:") ? t("project.folderUnlinked") : root;
}

export function shortPath(root: string): string {
  const home = "/Users/";
  if (root.startsWith(home)) {
    const rest = root.slice(home.length);
    const slash = rest.indexOf("/");
    if (slash > 0) return "~" + rest.slice(slash);
  }
  return projectPathLabel(root);
}

export function strategyLabel(strategy: string): string {
  if (!strategy) return "";
  return strategy.charAt(0).toUpperCase() + strategy.slice(1);
}

export function modelLabel(value: string, models: ModelInfo[]): string {
  if (!value || value === "auto") return t("settings.models.autoFirstAvailable");
  const found = findModel(models, value);
  return found ? `${found.provider} / ${found.id}` : value.replace("::", " / ");
}

export function approvalPolicyLabel(policy: string | undefined): string {
  if (policy === "ask") return t("settings.askEachWrite");
  if (policy === "readonly") return t("common.readOnlyText");
  return t("settings.autoAllowProjectWrites");
}

export function thinkingLevelLabel(level: string | undefined): string {
  const found = THINKING_LEVELS.find((item) => item.value === level);
  return found ? t(found.short) : t("common.medium");
}

export function isActiveStatus(status: string): boolean {
  return ["executing", "running", "verifying", "exploring", "planning", "integrating", "reviewing"].includes(status);
}


export function depTone(status: string | undefined): "success" | "danger" | "warning" | "accent" | "default" {
  if (!status) return "default";
  if (status === "succeeded") return "success";
  if (status === "failed") return "danger";
  if (status === "running" || status === "verifying") return "accent";
  if (status === "waiting_approval" || status === "waiting_question" || status === "blocked") return "warning";
  return "default";
}


export function stageKindLabel(kind: string): string {
  switch (kind) {
    case "spec": return t("mission.requirementsLabel");
    case "plan": return t("common.plan");
    case "implement": return t("action.execute");
    case "verify": return t("verify.title");
    case "deliver": return t("mission.delivery");
    case "retro": return t("common.retrospective");
    case "repro": return t("common.repro");
    case "baseline": return t("common.baseline");
    default: return kind;
  }
}

export function gateNameLabel(name: string): string {
  switch (name) {
    case "plan_lint": return t("mission.planLint");
    case "architect_review": return t("mission.architectureReview");
    case "plan_approval": return t("mission.planApproval");
    case "spec_approval": return t("mission.specConfirmation");
    case "tasks_merged": return t("verify.taskCompletionCheck");
    case "redteam": return t("evolution.redTeamReview");
    case "acceptance": return t("mission.acceptanceConfirmation");
    default: return name;
  }
}

export function inboxKindLabel(kind: string): string {
  switch (kind) {
    case "approval": return t("status.awaitingApprovalLabel");
    case "tool_approval": return t("settings.toolApprovalLabel");
    case "plan_change": return t("mission.planChangeApproval");
    case "triage": return t("mission.failureNeedsAttention");
    case "env": return t("error.envIssueNeedsHuman");
    case "replan": return t("status.replanningNeeded");
    case "redteam": return t("status.redTeamNeedsConfirm");
    case "planner_error": return t("status.planningFailed");
    default: return kind;
  }
}

export function timeHM(ts: number): string {
  const d = new Date(ts);
  const pad = (n: number) => (n < 10 ? "0" + n : String(n));
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}


export function pipelineLabel(pipeline: string): string {
  switch (pipeline) {
    case "quick": return t("common.quick");
    case "standard": return t("common.standard");
    case "full": return t("common.full");
    case "bugfix": return t("common.bugfix");
    case "refactor": return t("common.refactor");
    default: return pipeline;
  }
}
