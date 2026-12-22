import type { EvolutionProposal } from "../../types";

export function proposalTitle(p: EvolutionProposal): string {
  const change = p.proposed_change || {};
  return change.title || p.target_id || p.id.slice(0, 8);
}

export function generatedLabel(p: EvolutionProposal): string {
  const generated = p.proposed_change?.generated_by;
  if (generated === "llm") return "模型提炼";
  if (generated === "rule") return "规则提炼";
  if (generated === "curator") return "记忆园丁";
  return "手工创建";
}

/** Full proposal body: knowledge rule, skill content, mutation or config JSON. */
export function proposalBody(p: EvolutionProposal): string {
  const change = p.proposed_change || {};
  if (p.target_kind === "knowledge") return change.rule || "";
  if (p.target_kind === "skill") {
    return `技能 ${change.skill_id || p.target_id || ""}\n${change.content || ""}`;
  }
  if (p.target_kind === "playbook") return change.content || "";
  if (change.mutation) return "变更 " + JSON.stringify(change.mutation, null, 2);
  if (change.config) return "配置 " + JSON.stringify(change.config, null, 2);
  return JSON.stringify(change, null, 2);
}
