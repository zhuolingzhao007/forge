import type { SkillInfo } from "../types";
import { t, msgKey, type MessageKey } from "../i18n";

export type SkillSourceFilter = "all" | "builtin" | "overlay";

/** Real phases consumed by SkillRegistry::select_for_phase / task_skill_ids / default_chat_skill_ids. */
export const SKILL_PHASE_OPTIONS: { value: string; label: MessageKey; hint: MessageKey }[] = [
  { value: "chat", label: msgKey("nav.chat"), hint: msgKey("chat.regularPhase") },
  { value: "plan", label: msgKey("status.planningTitle"), hint: msgKey("mission.teamPlanningPhase") },
  { value: "implement", label: msgKey("mission.implementPhase"), hint: msgKey("mission.codingPhase") },
  { value: "review", label: msgKey("action.review"), hint: msgKey("mission.codeReviewPhase") },
  { value: "verify", label: msgKey("verify.title"), hint: msgKey("verify.checkPhase") },
];

export function phaseLabel(value: string): string {
  const found = SKILL_PHASE_OPTIONS.find((p) => p.value === value);
  return found ? t(found.label) : value;
}

/** Multi-token AND over id/description/phases; source filter on effective origin. */
export function filterSkills(skills: SkillInfo[], query: string, filter: SkillSourceFilter): SkillInfo[] {
  const tokens = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  return skills.filter((skill) => {
    if (filter === "builtin" && skill.source !== "builtin") return false;
    if (filter === "overlay" && skill.source !== "overlay") return false;
    if (tokens.length === 0) return true;
    const hay = `${skill.id} ${skill.description || ""} ${(skill.phases || []).join(" ")}`.toLowerCase();
    return tokens.every((t) => hay.includes(t));
  });
}

export function validateSkillDraft(input: { id: string; content: string }): string | null {
  const id = input.id.trim();
  if (!id) return t("error.skillIdRequired");
  if (id.length > 64 || !/^[A-Za-z0-9_-]+$/.test(id)) {
    return t("error.invalidSkillId");
  }
  if (!input.content.trim()) return t("error.skillContentRequired");
  return null;
}

/** Parses comma-separated tool names into a trimmed deduped list (empty input clears the list). */
export function parseToolNames(text: string): string[] {
  const out: string[] = [];
  for (const part of text.split(/[,，]/)) {
    const t = part.trim();
    if (t && /^[A-Za-z0-9_-]+$/.test(t) && t.length <= 64 && !out.includes(t)) out.push(t);
  }
  return out;
}

/** Known phases in canonical order, then any custom phase strings (preserved, never dropped). */
export function orderedPhases(selected: string[]): string[] {
  const out: string[] = [];
  for (const opt of SKILL_PHASE_OPTIONS) {
    if (selected.includes(opt.value)) out.push(opt.value);
  }
  for (const p of selected) {
    const trimmed = p.trim();
    if (trimmed && !out.includes(trimmed)) out.push(trimmed);
  }
  return out;
}
