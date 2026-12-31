import type { EvolutionExperiment, EvolutionProposal, EvolutionSampleRecord } from "../types";
import { t, msgKey, type MessageKey } from "../i18n";

export type EvolutionLevelId = "L1" | "L2" | "L3" | "L4" | "L5";

export interface LevelMeta {
  id: EvolutionLevelId;
  title: MessageKey;
  shortTitle: MessageKey;
  whatChanges: MessageKey;
  whereItTakesEffect: MessageKey;
  howToVerify: MessageKey;
  targetKinds: string[];
}

export interface LocalizedLevelMeta {
  id: EvolutionLevelId;
  title: string;
  shortTitle: string;
  whatChanges: string;
  whereItTakesEffect: string;
  howToVerify: string;
  targetKinds: string[];
}

export const EVOLUTION_LEVELS: LevelMeta[] = [
  {
    id: "L1",
    title: msgKey("knowledge.experienceTypes"),
    shortTitle: msgKey("knowledge.experience"),
    whatChanges: msgKey("knowledge.distillDesc"),
    whereItTakesEffect: msgKey("evolution.promotionDesc"),
    howToVerify: msgKey("evolution.replayEvidenceHint"),
    targetKinds: ["knowledge", "playbook"],
  },
  {
    id: "L2",
    title: msgKey("evolution.skillsSopPolicy"),
    shortTitle: msgKey("skills.skillsAndSop"),
    whatChanges: msgKey("skills.configScopeDesc"),
    whereItTakesEffect: msgKey("evolution.policyScopesDesc"),
    howToVerify: msgKey("evolution.replayTestHint"),
    targetKinds: ["skill", "workflow", "context_policy"],
  },
  {
    id: "L3",
    title: msgKey("evolution.agentsRoutingTopology"),
    shortTitle: msgKey("settings.agentsRouting"),
    whatChanges: msgKey("evolution.agentTargetDesc"),
    whereItTakesEffect: msgKey("evolution.agentPromotionDesc"),
    howToVerify: msgKey("evolution.replayAdoptHint"),
    targetKinds: ["agent", "provider", "team"],
  },
  {
    id: "L4",
    title: msgKey("settings.toolsRuntimeParams"),
    shortTitle: msgKey("settings.runtimeParams"),
    whatChanges: msgKey("lab.nonSecurityParamsDesc"),
    whereItTakesEffect: msgKey("settings.toolGatewayDesc"),
    howToVerify: msgKey("evolution.replayExperimentDesc"),
    targetKinds: ["tool", "runtime_component"],
  },
  {
    id: "L5",
    title: msgKey("evolution.selfBootstrapTitle"),
    shortTitle: msgKey("graph.bootstrapCode"),
    whatChanges: msgKey("evolution.codePatchProposalDesc"),
    whereItTakesEffect: msgKey("lab.promotionFlowDesc"),
    howToVerify: msgKey("lab.releasePreviewDesc"),
    targetKinds: ["code_patch"],
  },
];

export function isCodePatchProposal(p: Pick<EvolutionProposal, "proposed_change">): boolean {
  return Boolean(p && p.proposed_change && typeof p.proposed_change === "object" && (p.proposed_change as Record<string, unknown>).code_patch);
}

export function proposalCodePatch(p: Pick<EvolutionProposal, "proposed_change">): Record<string, unknown> | null {
  const raw = (p.proposed_change as Record<string, unknown> | undefined)?.code_patch;
  return raw && typeof raw === "object" ? (raw as Record<string, unknown>) : null;
}

export function levelForProposal(p: Pick<EvolutionProposal, "target_kind" | "proposed_change">): EvolutionLevelId {
  if (isCodePatchProposal(p)) return "L5";
  for (const lvl of EVOLUTION_LEVELS) {
    if (lvl.targetKinds.includes(p.target_kind)) return lvl.id;
  }
  return "L1";
}

export function levelMeta(id: EvolutionLevelId): LocalizedLevelMeta {
  const meta = EVOLUTION_LEVELS.find((l) => l.id === id) || EVOLUTION_LEVELS[0];
  return {
    ...meta,
    title: t(meta.title),
    shortTitle: t(meta.shortTitle),
    whatChanges: t(meta.whatChanges),
    whereItTakesEffect: t(meta.whereItTakesEffect),
    howToVerify: t(meta.howToVerify),
  };
}

export function proposalMatchesLevel(p: Pick<EvolutionProposal, "target_kind" | "proposed_change">, filter: EvolutionLevelId | "all"): boolean {
  if (filter === "all") return true;
  return levelForProposal(p) === filter;
}

export function targetEffectDescription(targetKind: string, proposedChange?: Record<string, unknown>): string {
  if (proposedChange && proposedChange.code_patch) {
    return levelMeta("L5").whereItTakesEffect;
  }
  switch (targetKind) {
    case "knowledge":
      return t("knowledge.injectionScopeDesc");
    case "playbook":
      return t("knowledge.playbookSectionDesc");
    case "skill":
      return t("skills.injectionHint");
    case "workflow":
      return t("settings.defaultPipelineDescTeam");
    case "context_policy":
      return t("settings.contextBudgetDesc");
    case "agent":
      return t("evolution.activateRevisionDescActivates");
    case "provider":
      return t("settings.defaultModelHint");
    case "team":
      return t("evolution.teamRevisionScope");
    case "tool":
      return t("settings.toolGatewayLimitsDesc");
    case "runtime_component":
      return t("settings.missionConcurrencyHint");
    default:
      return t("evolution.promotionPointerHint");
  }
}

export interface VariantStats {
  runs: number;
  passed: number;
  passRate: number;
  avgDurationMs: number;
}

export interface ExperimentComparisonView {
  experimentId: string;
  status: string;
  kind: string;
  hasSamples: boolean;
  baseline: VariantStats;
  candidate: VariantStats;
}

function statsOf(rows: EvolutionSampleRecord[]): VariantStats {
  const n = rows.length;
  if (n === 0) return { runs: 0, passed: 0, passRate: 0, avgDurationMs: 0 };
  const passed = rows.filter((r) => Boolean(r.task_success)).length;
  const avg = rows.reduce((acc, r) => acc + Number(r.duration_ms || 0), 0) / n;
  return { runs: n, passed, passRate: passed / n, avgDurationMs: Math.round(avg) };
}

/** Pick the most recent experiment that has real samples and summarize baseline vs candidate. */
export function bestComparisonForProposal(
  proposalId: string,
  experiments: EvolutionExperiment[],
  sampleMap: Record<string, EvolutionSampleRecord[]>,
): ExperimentComparisonView | null {
  const related = experiments
    .filter((e) => e.proposal_id === proposalId)
    .slice()
    .sort((a, b) => Number(b.created_at || 0) - Number(a.created_at || 0));
  for (const exp of related) {
    const samples = sampleMap[exp.id] || [];
    if (samples.length === 0) continue;
    const b = samples.filter((s) => s.variant_id === "baseline");
    const c = samples.filter((s) => s.variant_id === "candidate");
    const kind = exp.specification ? String(exp.specification.kind || "manual") : "manual";
    return {
      experimentId: exp.id,
      status: exp.status,
      kind,
      hasSamples: b.length > 0 || c.length > 0,
      baseline: statsOf(b),
      candidate: statsOf(c),
    };
  }
  return null;
}
