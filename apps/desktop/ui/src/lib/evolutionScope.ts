import type { EvolutionProposal } from "../types";
import { t } from "../i18n";

type ScopedProposal = Pick<EvolutionProposal, "target_kind" | "proposed_change">;
export type ScopeMode = "project" | "global";
export type EvolutionViewScope = "project" | "all";

const BINDABLE_KINDS: Record<string, true> = {
  knowledge: true,
  skill: true,
  workflow: true,
  context_policy: true,
  agent: true,
};

export function isProjectBindableKind(targetKind: string): boolean {
  return BINDABLE_KINDS[targetKind] === true;
}

export function defaultScopeModeOf(proposal: ScopedProposal): ScopeMode {
  if (!isProjectBindableKind(proposal.target_kind)) return "global";
  const change = proposal.proposed_change || {};
  if (change.scope_preference === "global") return "global";
  if (change.project_scope_id === "global") return "global";
  return "project";
}

/** Explicit project id bound to a proposal, or null for global/unassigned. */
export function proposalScopeProjectId(proposal: ScopedProposal): string | null {
  const change = proposal.proposed_change || {};
  const normalize = (v: unknown): string | null =>
    typeof v === "string" && v.trim() !== "" && v.trim() !== "global" ? v.trim() : null;
  if (typeof change.project_scope_id === "string" && change.project_scope_id.trim() !== "") {
    return normalize(change.project_scope_id);
  }
  if (proposal.target_kind === "knowledge") {
    const scoped = normalize(change.scope?.projectId);
    if (scoped) return scoped;
    if (change.scope?.projectId === "global" || change.scope?.scope === "global") return null;
  }
  return null;
}

export function isGlobalProposalScope(proposal: ScopedProposal): boolean {
  if (!isProjectBindableKind(proposal.target_kind)) return true;
  const change = proposal.proposed_change || {};
  return (
    change.scope_preference === "global" ||
    change.project_scope_id === "global" ||
    change.scope?.projectId === "global"
  );
}

export function proposalScopeBadge(
  proposal: ScopedProposal,
  projects: { id: string; name: string }[],
  currentProjectId?: string,
): string {
  if (!isProjectBindableKind(proposal.target_kind)) return t("common.global");
  const change = proposal.proposed_change || {};
  const pid = proposalScopeProjectId(proposal);
  const explicitlyGlobal =
    change.scope_preference === "global" ||
    change.project_scope_id === "global" ||
    change.scope?.projectId === "global";
  if (explicitlyGlobal) return t("common.global");
  if (pid) {
    if (currentProjectId && pid === currentProjectId) return t("project.thisProjectLabel");
    const found = projects.find((p) => p.id === pid);
    return found ? found.name : t("project.projectLabel", { id: pid.slice(0, 8) });
  }
  return t("settings.defaultToThisProject");
}

export function findingScopeMode(finding: { scope?: string; targetKind?: string }): ScopeMode {
  if (finding.targetKind === "team") return "global";
  return finding.scope === "global" ? "global" : "project";
}

export function pointerScopeLabel(
  scopeKind: string,
  scopeId: string,
  currentProjectId?: string,
  projects: { id: string; name: string }[] = [],
): string {
  if (scopeKind !== "project") return t("common.global");
  if (currentProjectId && scopeId === currentProjectId) return t("project.thisProjectLabel");
  const found = projects.find((p) => p.id === scopeId);
  return found ? found.name : t("project.projectLabel", { id: scopeId.slice(0, 8) });
}
