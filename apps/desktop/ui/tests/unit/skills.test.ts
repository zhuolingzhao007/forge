import { describe, expect, test } from "nsh/test";
import { filterSkills, orderedPhases, parseToolNames, validateSkillDraft } from "../../src/lib/skills";
import type { SkillInfo } from "../../src/types";

function skill(partial: Partial<SkillInfo> & { id: string }): SkillInfo {
  return {
    version: "1.0.0",
    description: "",
    content: "# body",
    phases: [],
    requiresTools: [],
    maxContextTokens: 1500,
    manual: false,
    builtin: false,
    source: "overlay",
    ...partial,
  };
}

describe("skill filtering and draft helpers", () => {
  const list = [
    skill({ id: "review-changes", description: "Review code changes", phases: ["review"], source: "builtin", builtin: true }),
    skill({ id: "review-custom", description: "My review overlay", phases: ["review"], source: "overlay", builtin: true }),
    skill({ id: "my-deploy", description: "Deploy helper", manual: true }),
  ];

  test("filterSkills combines source filter and multi-token query", () => {
    expect(filterSkills(list, "", "all")).toHaveLength(3);
    expect(filterSkills(list, "", "builtin").map((s) => s.id)).toEqual(["review-changes"]);
    expect(filterSkills(list, "", "overlay").map((s) => s.id)).toEqual(["review-custom", "my-deploy"]);
    expect(filterSkills(list, "REVIEW overlay", "all").map((s) => s.id)).toEqual(["review-custom"]);
    expect(filterSkills(list, "review", "builtin").map((s) => s.id)).toEqual(["review-changes"]);
  });

  test("validateSkillDraft checks id alphabet and non-empty content", () => {
    expect(validateSkillDraft({ id: "my-skill_1", content: "x" })).toBeNull();
    expect(validateSkillDraft({ id: "", content: "x" })).toContain("id");
    expect(validateSkillDraft({ id: "a/b", content: "x" })).toContain("字母");
    expect(validateSkillDraft({ id: "ok", content: "  " })).toContain("正文");
  });

  test("orderedPhases and parseToolNames dedupe without losing custom entries", () => {
    expect(orderedPhases(["review", "chat", "custom"])).toEqual(["chat", "review", "custom"]);
    expect(parseToolNames("read_file, edit_file，read_file, , bad/name")).toEqual(["read_file", "edit_file"]);
  });
});
