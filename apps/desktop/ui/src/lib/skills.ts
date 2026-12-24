import type { SkillInfo } from "../types";

export type SkillSourceFilter = "all" | "builtin" | "overlay";

/** Real phases consumed by SkillRegistry::select_for_phase / task_skill_ids / default_chat_skill_ids. */
export const SKILL_PHASE_OPTIONS: { value: string; label: string; hint: string }[] = [
  { value: "chat", label: "对话", hint: "普通对话阶段" },
  { value: "plan", label: "规划", hint: "团队规划阶段" },
  { value: "implement", label: "实现", hint: "编码执行阶段" },
  { value: "review", label: "评审", hint: "代码评审阶段" },
  { value: "verify", label: "验证", hint: "验证检查阶段" },
];

export function phaseLabel(value: string): string {
  return SKILL_PHASE_OPTIONS.find((p) => p.value === value)?.label || value;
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
  if (!id) return "请填写技能 id";
  if (id.length > 64 || !/^[A-Za-z0-9_-]+$/.test(id)) {
    return "技能 id 只能包含字母、数字、-、_，长度 1–64";
  }
  if (!input.content.trim()) return "请填写技能正文内容";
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
