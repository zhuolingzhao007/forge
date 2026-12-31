import type { CodePatch, CodePatchFile } from "../api/evolution";
import type { EvolutionProposal, JsonValue } from "../types";
import { t, msgKey, type MessageKey } from "../i18n";

/** Pure presentation/decision helpers for the Evolution Center closed loop. */

/** Local-first app: the person at the machine is the approver of every promotion. */
export const LOCAL_APPROVER = "本地用户";

export const DEFAULT_OVERRIDE_REASON = "人工审阅提案内容后采纳（未做对照实验）";

function patchFile(value: JsonValue): CodePatchFile {
  if (!value || typeof value !== "object" || Array.isArray(value)
    || typeof value.path !== "string" || !value.path.trim()
    || typeof value.content !== "string" || !value.content.trim()) {
    throw new Error(t("error.patchFileFieldsRequired"));
  }
  const hash = value.expected_blake3 ?? value.expectedBlake3;
  if (hash != null && typeof hash !== "string") throw new Error(t("error.blake3TypeError"));
  return { path: value.path, content: value.content, expected_blake3: hash ?? undefined };
}

/** Normalize pasted JSON to the bridge's flat files form before sending it. */
export function parseCodePatch(input: { summary?: string; codePatchText?: string; files?: CodePatchFile[] }): CodePatch {
  let summary = input.summary?.trim();
  let files: JsonValue | undefined = input.files;
  if (!files && input.codePatchText) {
    const parsed: JsonValue = JSON.parse(input.codePatchText);
    if (Array.isArray(parsed)) {
      files = parsed;
    } else if (parsed && typeof parsed === "object") {
      if (typeof parsed.summary === "string") summary ||= parsed.summary.trim();
      const patch = parsed.code_patch ?? parsed.codePatch;
      files = parsed.files ?? (patch && typeof patch === "object" && !Array.isArray(patch) ? patch.files : undefined);
    }
  }
  if (!Array.isArray(files) || !files.length) throw new Error(t("error.patchNeedsFile"));
  const [first, ...rest] = files.map(patchFile);
  return { summary: summary || t("lab.manualPatchDesc"), files: [first, ...rest] };
}

export type ProposalActionMode = "direct" | "review" | "none";

export function proposalActionState(
  status: string,
  hasEvaluatedExperiment: boolean,
): { mode: ProposalActionMode; label: string } {
  if (status === "promoted" || status === "rejected" || status === "rolled_back") {
    return { mode: "none", label: "" };
  }
  if ((status === "eligible" || status === "awaiting_approval") && hasEvaluatedExperiment) {
    return { mode: "direct", label: t("action.approveAndApply") };
  }
  if (status === "inconclusive") {
    return { mode: "review", label: t("evolution.inconclusiveAdoptTag") };
  }
  return { mode: "review", label: t("action.reviewAndAdopt") };
}

export type PromotionImpact = {
  consumer: string;
  where: string;
  detail: string;
  live: boolean;
};

/** Describes the REAL runtime consumer and scope of adopting a proposal. */
export function promotionImpact(
  proposal: Pick<EvolutionProposal, "target_kind" | "target_id" | "proposed_change">,
  currentProjectName?: string | null,
): PromotionImpact {
  if (proposal.proposed_change?.code_patch) {
    return {
      consumer: t("evolution.bootstrapPatchLabel"),
      where: t("graph.runtimeBundleNote"),
      detail:
        t("evolution.labPipelineDesc"),
      live: true,
    };
  }
  switch (proposal.target_kind) {
    case "knowledge": {
      const pid = proposal.proposed_change?.scope?.projectId;
      const isGlobal = pid === "global" || proposal.proposed_change?.scope?.scope === "global";
      return {
        consumer: t("knowledge.projectMemoryLabel"),
        where: isGlobal ? t("knowledge.globalScopeDesc") : t("knowledge.scopeProjectRelevant"),
        detail: t("knowledge.experienceWriteNote"),
        live: true,
      };
    }
    case "skill":
      return {
        consumer: t("skills.skillOverrideLabel"),
        where: t("skills.injectScopeDesc"),
        detail: t("evolution.skillOverrideDesc"),
        live: true,
      };
    case "context_policy": {
      const budget = proposal.proposed_change?.config?.max_total_tokens;
      return {
        consumer: t("evolution.contextBudget"),
        where: t("knowledge.contextAssemblyDesc"),
        detail: budget
          ? t("evolution.tokenBudgetAdjustDesc", { budget })
          : t("evolution.contextBudgetProposalDesc"),
        live: true,
      };
    }
    case "playbook":
      return {
        consumer: t("knowledge.projectPlaybook"),
        where: t("knowledge.projectContextDesc"),
        detail: t("evolution.playbookSwitchDesc"),
        live: true,
      };
    case "agent":
      return {
        consumer: t("evolution.agentActiveRevision"),
        where: t("evolution.presetScopeOnly", { target: proposal.target_id || "builtin:general" }),
        detail: t("evolution.activateRevisionDescSwitches"),
        live: true,
      };
    case "team":
      return {
        consumer: t("evolution.teamActiveRevision"),
        where: t("mission.templateRunNote", { target: proposal.target_id || "-" }),
        detail: t("evolution.activateTeamRevisionDesc"),
        live: true,
      };
    case "workflow":
      return {
        consumer: t("mission.teamPipelineTemplateLabel"),
        where: t("settings.defaultPipelineDescTemplate"),
        detail:
          t("settings.pipelineNote"),
        live: true,
      };
    case "tool":
      return {
        consumer: t("settings.toolGatewayParams"),
        where: t("settings.toolGatewayScopeLabel"),
        detail:
          t("settings.runtimeLimitsNote"),
        live: true,
      };
    case "provider":
      return {
        consumer: t("settings.modelRoutingLabel"),
        where: t("settings.defaultModelScopeDesc"),
        detail:
          t("settings.preferredModelNote"),
        live: true,
      };
    case "runtime_component":
      return {
        consumer: t("settings.teamConcurrency"),
        where: t("settings.missionRunnerDesc"),
        detail:
          t("mission.maxConcurrencyDesc"),
        live: true,
      };
    default:
      return {
        consumer: proposal.target_kind,
        where: t("status.unknown"),
        detail: t("error.unknownTargetType"),
        live: false,
      };
  }
}

export function summarizeSkipReasons(report: { skip_reasons?: { kind: string; reason: string }[] }): string {
  const reasons = report.skip_reasons ?? [];
  if (reasons.length === 0) return "";
  const counts: Record<string, number> = {};
  for (const r of reasons) {
    const key = String(r?.reason || "other");
    counts[key] = (counts[key] || 0) + 1;
  }
  const parts: string[] = [];
  if (counts.active_proposal) parts.push(t("evolution.activeProposalsCount", { n: counts.active_proposal }));
  if (counts.cooldown) parts.push(t("evolution.cooldownCount", { n: counts.cooldown }));
  if (counts.below_threshold) parts.push(t("evolution.belowThreshold", { n: counts.below_threshold }));
  if (counts.batch_limit) parts.push(t("verify.overLimitTypes", { n: counts.batch_limit }));
  const other = reasons.length - parts.reduce((n, s) => n + (Number(s.match(/\d+/)?.[0] || 0)), 0);
  if (other > 0) parts.push(t("common.otherCategories", { n: other }));
  return parts.length > 0 ? t("evolution.skipReasons", { parts: parts.join("、") }) : "";
}

export function experienceStatusLabel(status?: string | null): string {
  if (!status) return "";
  const map: Record<string, MessageKey> = {
    active: msgKey("knowledge.injectionEnabled"),
    promoted: msgKey("knowledge.injectionEnabled"),
    candidate: msgKey("lab.candidateNotInjected"),
    validated: msgKey("status.validatedNotEnabled"),
    deprecated: msgKey("status.injectionDisabled"),
  };
  return map[status] ? t(map[status]) : status;
}
