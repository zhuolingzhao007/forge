import type { SkillInfo } from "../../src/types";
import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

const SKILLS: SkillInfo[] = [
  {
    id: "review-changes",
    version: "1.2.0",
    description: "Review code changes",
    content: "# Review\nCheck behavior",
    phases: ["review"],
    requiresTools: ["read_file"],
    maxContextTokens: 500,
    manual: false,
    builtin: true,
    source: "builtin",
  },
  {
    id: "my-overlay",
    version: "1.0.0",
    description: "Project overlay skill",
    content: "# Overlay\nSteps",
    phases: [],
    requiresTools: [],
    maxContextTokens: 600,
    manual: true,
    builtin: false,
    source: "overlay",
  },
];

async function openSkills() {
  let skillsState = SKILLS.map((s) => ({ ...s }));
  const mock = createForgeMock({
    routes: {
      "/skills": () => ({ skills: skillsState }),
      "/skills/save": (body) => {
        skillsState = skillsState.map((s) => (s.id === body.id ? { ...s, ...body } : s));
        const skill = skillsState.find((s) => s.id === body.id);
        if (!skill) throw new Error("Missing test skill " + body.id);
        return { ok: true, skill };
      },
      "/skills/delete": (body) => {
        skillsState = skillsState.filter((s) => s.id !== body.id || s.builtin);
        for (const s of skillsState) if (s.id === body.id && s.builtin) s.source = "builtin";
        return { ok: true, restoredBuiltin: skillsState.some((s) => s.id === body.id && s.builtin), id: body.id };
      },
    },
  });
  const app = await openForge(mock);
  await waitText(app, "今天想让 Forge 做什么？");
  await app.press("id:settings-open");
  await app.waitFor("id:settings-tab-skills");
  await app.press("id:settings-tab-skills");
  await app.waitFor("id:skill-detail-review-changes");
  await waitText(app, "2 个技能 · 内置 + 数据目录覆盖");
  return { mock, app };
}

describe("Skills settings master-detail", () => {
  test("lists, searches and filters skills and switches detail on selection", async () => {
    const { app } = await openSkills();
    expect(app.shows("id:skill-select-review-changes")).toBe(true);
    expect(app.shows("id:skill-select-my-overlay")).toBe(true);

    // First skill selected by default: detail pane shows its metadata and content.
    expect(textIncludes(app, "Review code changes")).toBe(true);
    expect(app.texts("id:skill-detail-phase-values").join(" ")).toContain("review · 评审");
    expect(app.texts("id:skill-detail-review-changes").join(" ")).toContain("read_file");
    expect(app.texts("id:skill-detail-review-changes").join(" ")).not.toContain("手动");
    expect(textIncludes(app, "上下文上限：500 tokens")).toBe(true);
    expect(textIncludes(app, "# Review\nCheck behavior")).toBe(true);
    expect(app.shows("id:skill-edit-review-changes")).toBe(true);
    // Built-in skills cannot be deleted; selecting the overlay shows its delete action.
    expect(app.shows("id:skill-delete-review-changes")).toBe(false);

    await app.press("id:skill-select-my-overlay");
    await app.waitFor("id:skill-detail-my-overlay");
    expect(app.texts("id:skill-detail-phase-values").join(" ")).toContain("所有阶段");
    expect(app.shows("id:skill-tools-none")).toBe(true);
    expect(app.texts("id:skill-detail-my-overlay").join(" ")).not.toContain("read_file");
    expect(textIncludes(app, "上下文上限：600 tokens")).toBe(true);
    expect(textIncludes(app, "上下文上限：500 tokens")).toBe(false);
    expect(app.texts("id:skill-detail-my-overlay").join(" ")).toContain("手动");
    expect(app.shows("id:skill-delete-my-overlay")).toBe(true);

    // Search narrows left list without losing right-pane selection.
    await app.type("id:skill-search", "my-overlay");
    await app.waitUntil(() => !app.shows("id:skill-select-review-changes"));
    expect(app.shows("id:skill-select-my-overlay")).toBe(true);
    await app.clear("id:skill-search");
    await app.waitFor("id:skill-select-review-changes");

    // Source filter narrows left list.
    await app.press("id:skill-filter-builtin");
    await app.waitUntil(() => !app.shows("id:skill-select-my-overlay"));
    expect(app.shows("id:skill-select-review-changes")).toBe(true);
    await app.press("id:skill-filter-all");
    await app.waitFor("id:skill-select-my-overlay");
  });

  test("edits overlay with phase chips and preserves tools, budget and manual flag", async () => {
    const { mock, app } = await openSkills();
    await app.press("id:skill-select-my-overlay");
    await app.press("id:skill-edit-my-overlay");
    await waitText(app, "编辑技能 · my-overlay");
    expect(app.value("id:skill-id")).toBe("my-overlay");
    expect(app.value("id:skill-description")).toBe("Project overlay skill");
    expect(app.value("id:skill-content")).toBe("# Overlay\nSteps");

    // Toggle known phases via chips (canonical order: chat before implement).
    await app.press("id:skill-phase-implement");
    await app.press("id:skill-phase-chat");
    await waitText(app, "当前：chat, implement");

    await app.press("id:skill-save");
    await app.waitUntil(() => mock.count("/skills/save") === 1);
    expect(mock.last("/skills/save")!.body).toEqual({
      id: "my-overlay",
      description: "Project overlay skill",
      content: "# Overlay\nSteps",
      phases: ["chat", "implement"],
      requiresTools: [],
      maxContextTokens: 600,
      manual: true,
    });
    await app.waitFor("id:skill-detail-my-overlay");
    await waitText(app, "已保存技能 my-overlay");
  });

  test("customizing a builtin skill carries its metadata into the override", async () => {
    const { mock, app } = await openSkills();
    await app.press("id:skill-edit-review-changes");
    await waitText(app, "自定义覆盖内置技能 · review-changes");
    await app.clear("id:skill-description");
    await app.type("id:skill-description", "Updated review description");
    await app.press("id:skill-save");
    await app.waitUntil(() => mock.count("/skills/save") === 1);
    const body = mock.last("/skills/save")!.body;
    expect(body.id).toBe("review-changes");
    expect(body.description).toBe("Updated review description");
    expect(body.phases).toEqual(["review"]);
    expect(body.requiresTools).toEqual(["read_file"]);
    expect(body.maxContextTokens).toBe(500);
    expect(body.manual).toBe(false);
    await app.waitFor("id:skill-detail-review-changes");
  });

  test("duplicate prefills a new id and blocks accidental same-id overwrite", async () => {
    const { mock, app } = await openSkills();
    await app.press("id:skill-duplicate");
    expect(app.value("id:skill-id")).toBe("review-changes-copy");
    await app.clear("id:skill-id");
    await app.type("id:skill-id", "review-changes");
    await app.press("id:skill-save");
    await waitText(app, "已存在");
    expect(mock.count("/skills/save")).toBe(0);

    await app.clear("id:skill-id");
    await app.type("id:skill-id", "my-review-copy");
    await app.press("id:skill-save");
    await app.waitUntil(() => mock.count("/skills/save") === 1);
    expect(mock.last("/skills/save")!.body.id).toBe("my-review-copy");
  });

  test("delete requires inline confirmation and cancel is non-destructive", async () => {
    const { mock, app } = await openSkills();
    await app.press("id:skill-select-my-overlay");
    await app.press("id:skill-delete-my-overlay");
    await app.waitFor("id:skill-delete-my-overlay-confirm");
    expect(mock.count("/skills/delete")).toBe(0);

    await app.press("id:skill-delete-my-overlay-cancel");
    await app.waitUntil(() => !app.shows("id:skill-delete-my-overlay-confirm"));
    expect(mock.count("/skills/delete")).toBe(0);

    await app.press("id:skill-delete-my-overlay");
    await app.press("id:skill-delete-my-overlay-confirm");
    await app.waitUntil(() => mock.count("/skills/delete") === 1);
    expect(mock.last("/skills/delete")!.body).toEqual({ id: "my-overlay" });
    await waitText(app, "已删除");
  });

  test("在对话中使用 inserts /skill-id at front of draft and closes settings", async () => {
    const { mock, app } = await openSkills();
    await app.press("id:skill-select-my-overlay");
    await app.press("id:skill-use-in-chat");
    await app.waitUntil(() => !app.shows("id:settings-close"));
    expect((app.value("id:composer-input") || "").startsWith("/my-overlay")).toBe(true);
    // Never auto-sends a model run.
    expect(mock.count("/run")).toBe(0);
  });
});
