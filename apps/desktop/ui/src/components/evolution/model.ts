import type { EvolutionProposal } from "../../types";
import { t } from "../../i18n";

export function proposalTitle(p: EvolutionProposal): string {
  const change = p.proposed_change || {};
  return change.title || p.target_id || p.id.slice(0, 8);
}

export function generatedLabel(p: EvolutionProposal): string {
  const generated = p.proposed_change?.generated_by;
  if (generated === "llm") return t("common.modelDrafted");
  if (generated === "rule") return t("status.ruleDrafted");
  if (generated === "curator") return t("knowledge.memoryCurator");
  return t("evolution.createdManually");
}

/** Full proposal body: knowledge rule, skill content, mutation or config JSON. */
export function proposalBody(p: EvolutionProposal): string {
  const change = p.proposed_change || {};
  if (p.target_kind === "knowledge") return change.rule || "";
  if (p.target_kind === "skill") {
    return `${t("skills.skillWithId", { id: change.skill_id || p.target_id || "" })}\n${change.content || ""}`;
  }
  if (p.target_kind === "playbook") return change.content || "";
  if (change.mutation) return t("common.change") + " " + JSON.stringify(change.mutation, null, 2);
  if (change.config) return t("common.config") + " " + JSON.stringify(change.config, null, 2);
  return JSON.stringify(change, null, 2);
}
