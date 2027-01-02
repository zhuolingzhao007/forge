import { t } from "../i18n";

export function approvalPolicyLabel(policy: string | undefined): string {
  if (policy === "ask") return t("settings.askEachWrite");
  if (policy === "readonly") return t("common.readOnlyText");
  return t("settings.autoAllowProjectWrites");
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
