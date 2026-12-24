import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, waitText } from "../support/forgeMock";

const SKILLS = [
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
  const mock = createForgeMock({
    routes: {
      "/skills": { skills: SKILLS },
      "/skills/save": {},
      "/skills/delete": (body: any) => ({ restoredBuiltin: false, id: body ? body.id : "" }),
    },
  });
  const app = await openForge(mock);
  await waitText(app, "今天想让 Forge 做什么？");
  await app.press("id:settings-open");
  await app.waitFor("id:settings-tab-skills");
  await app.press("id:settings-tab-skills");
  await waitText(app, "2 个技能 · 内置 + 数据目录覆盖");
  return { mock, app };
}

describe("Skills page", () => {
  test("lists built-in and overlay skills with source and trigger chips", async () => {
    const { app } = await openSkills();
    await waitText(app, "Review code changes");
    await waitText(app, "Project overlay skill");
    expect(app.texts()).toContain("review-changes");
    expect(app.texts()).toContain("my-overlay");
    expect(app.texts()).toContain("v1.2.0");
    expect(app.texts()).toContain("内置");
    expect(app.texts()).toContain("数据目录");
    expect(app.texts()).toContain("仅手动 · /my-overlay");
    expect(app.texts()).toContain("自动");
    expect(app.texts()).toContain("阶段");
    expect(app.shows("id:skill-edit-review-changes")).toBe(true);
    // Built-in skills cannot be deleted; overlays can.
    expect(app.shows("id:skill-delete-review-changes")).toBe(false);
    expect(app.shows("id:skill-delete-my-overlay")).toBe(true);

    // Inline preview expands the clicked skill without a right panel.
    await app.press("id:skill-select-my-overlay");
    await app.waitFor("id:skill-detail-my-overlay");
    expect(app.texts()).toContain("依赖工具：无");
    expect(app.texts()).toContain("上下文上限：600 tokens");
  });

  test("edits an existing skill and posts the normalized input", async () => {
    const { mock, app } = await openSkills();
    await app.press("id:skill-edit-review-changes");
    await waitText(app, "编辑技能 · review-changes");
    expect(app.value("id:skill-id")).toBe("review-changes");
    expect(app.value("id:skill-description")).toBe("Review code changes");
    expect(app.value("id:skill-phases")).toBe("review");
    expect(app.value("id:skill-content")).toBe("# Review\nCheck behavior");
    await app.clear("id:skill-description");
    await app.type("id:skill-description", "Updated description");
    await app.waitUntil(() => app.value("id:skill-description") === "Updated description");
    await app.press("id:skill-save");
    await app.waitUntil(() => mock.count("/skills/save") >= 1);
    expect(mock.last("/skills/save")!.body).toEqual({
      id: "review-changes",
      description: "Updated description",
      content: "# Review\nCheck behavior",
      phases: ["review"],
      manual: false,
    });
    await waitText(app, "已保存技能 review-changes");
    await waitText(app, "新建技能");
  });

  test("deletes an overlay skill", async () => {
    const { mock, app } = await openSkills();
    await app.press("id:skill-delete-my-overlay");
    await app.waitUntil(() => mock.count("/skills/delete") >= 1);
    expect(mock.last("/skills/delete")!.body).toEqual({ id: "my-overlay" });
    await waitText(app, "已删除技能 my-overlay");
  });
});
