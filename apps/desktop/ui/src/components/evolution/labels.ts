import { t, msgKey, type MessageKey } from "../../i18n";

export const KIND_LABELS: Record<string, MessageKey> = {
  repeated_command: msgKey("evolution.repeatedCommand"),
  repeated_file_read: msgKey("common.repeatedFileRead"),
  repeated_diagnostic: msgKey("common.repeatedDiagnostics"),
  repeated_probe: msgKey("graph.repeatedProbe"),
  excessive_context: msgKey("status.contextOversized"),
  excessive_model_requests: msgKey("error.tooManyModelRequests"),
  context_overflow: msgKey("error.contextOverflow"),
  missing_knowledge: msgKey("knowledge.missingKnowledge"),
  missing_tool: msgKey("status.missingTool"),
  missing_capability: msgKey("status.missingCapability"),
  contract_mismatch: msgKey("status.contractMismatch"),
  duplicate_implementation: msgKey("evolution.duplicateImplementation"),
  build_contention: msgKey("graph.buildContention"),
  resource_wait: msgKey("status.resourceWait"),
  unnecessary_agent: msgKey("evolution.redundantAgentLabel"),
  long_critical_path: msgKey("graph.longCriticalPath"),
  user_correction: msgKey("evolution.userCorrectionLabel"),
  user_rejected_change: msgKey("git.userRejectedChange"),
  failed_correction: msgKey("status.correctionFailed"),
  regression: msgKey("status.regressionIntroduced"),
  successful_strategy: msgKey("lab.successfulStrategy"),
  successful_correction: msgKey("evolution.correctionSucceeded"),
};

export const TARGET_LABELS: Record<string, MessageKey> = {
  knowledge: msgKey("common.knowledge"),
  skill: msgKey("skills.title"),
  agent: "common.agent",
  team: msgKey("common.team"),
  tool: msgKey("common.tools"),
  provider: msgKey("settings.models.providerLabel"),
  workflow: msgKey("common.workflowTitle"),
  context_policy: msgKey("settings.contextPolicy"),
  runtime_component: msgKey("common.runtimeComponent"),
  runtime_bundle: msgKey("lab.runtimeBundleLabel"),
  playbook: msgKey("knowledge.playbook"),
};

export const STATUS_LABELS: Record<string, MessageKey> = {
  open: msgKey("status.pendingLabel"),
  accepted: msgKey("status.adopted"),
  promoted: msgKey("status.promoted"),
  rejected: msgKey("status.rejected"),
  dismissed: msgKey("status.dismissed"),
  candidate: msgKey("status.awaitingValidation"),
  proposed: msgKey("status.awaitingValidation"),
  eligible: msgKey("evolution.eligiblePromotion"),
  awaiting_approval: msgKey("status.awaitingApprovalPending"),
  planning: msgKey("status.planningLabel"),
  planned: msgKey("status.planned"),
  running: msgKey("status.runningLabel"),
  experimenting: msgKey("status.experimenting"),
  evaluated: msgKey("status.evaluated"),
  inconclusive: msgKey("status.inconclusiveText"),
  rolled_back: msgKey("status.rolledBack"),
};

export type ChipTone = "default" | "success" | "accent" | "warning" | "danger";

export const kindLabel = (kind: string) =>
  KIND_LABELS[kind] ? t(KIND_LABELS[kind]) : kind;
export const targetLabel = (kind: string) =>
  TARGET_LABELS[kind] ? t(TARGET_LABELS[kind]) : kind;
export const statusLabel = (status: string) =>
  STATUS_LABELS[status] ? t(STATUS_LABELS[status]) : status;

export const statusTone = (status: string): ChipTone =>
  status === "promoted" || status === "evaluated" || status === "accepted" || status === "eligible"
    ? "success"
    : status === "rejected" || status === "inconclusive"
      ? "danger"
      : status === "awaiting_approval" || status === "candidate" || status === "proposed" || status === "experimenting"
        ? "accent"
        : "default";

export const INSIGHT_AREA_LABELS: Record<string, MessageKey> = {
  performance: msgKey("common.performance"),
  workflow: msgKey("common.workflowLabel"),
  context: msgKey("common.context"),
  tools: msgKey("common.tools"),
  verification: msgKey("verify.title"),
  quality: msgKey("common.quality"),
};

export const INSIGHT_PRIORITY_LABELS: Record<string, MessageKey> = {
  high: msgKey("status.highPriority"),
  medium: msgKey("status.mediumPriority"),
  low: msgKey("common.lowPriority"),
};

export const insightAreaLabel = (area: string): string =>
  INSIGHT_AREA_LABELS[area] ? t(INSIGHT_AREA_LABELS[area]) : area;
export const insightPriorityLabel = (priority: string): string =>
  INSIGHT_PRIORITY_LABELS[priority] ? t(INSIGHT_PRIORITY_LABELS[priority]) : priority;
export const insightPriorityTone = (priority: string): ChipTone =>
  priority === "high" ? "danger" : priority === "low" ? "default" : "warning";

export const verdictLabel = (verdict: string): string =>
  verdict === "improved"
    ? t("status.improved")
    : verdict === "neutral"
      ? t("status.unchanged")
      : verdict === "regressed"
        ? t("status.regressed")
        : verdict === "no_data"
          ? t("common.noData")
          : verdict;

export const verdictTone = (verdict: string): ChipTone =>
  verdict === "improved" ? "success" : verdict === "regressed" ? "danger" : "default";

export const formatMs = (ms: number): string => {
  if (!ms || ms <= 0) return "0 ms";
  if (ms >= 60000) return t("time.minutes", { n: (ms / 60000).toFixed(1) });
  if (ms >= 1000) return t("time.secondsShort", { n: (ms / 1000).toFixed(1) });
  return `${Math.round(ms)} ms`;
};

export const truncateText = (text: string, max: number): string =>
  text.length > max ? `${text.slice(0, max)}…` : text;
