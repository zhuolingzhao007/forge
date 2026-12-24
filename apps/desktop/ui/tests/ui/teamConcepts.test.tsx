import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

const PROJECT = {
  id: "proj-1",
  name: "Forge",
  root: "/tmp/forge-project",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

function missionSummary(overrides: Record<string, unknown> = {}) {
  return {
    id: "m-auto",
    projectId: "proj-1",
    title: "高自治重构任务",
    objective: "并行重构模块",
    pipeline: "quick",
    autonomy: 3,
    status: "running",
    pauseReason: null,
    priority: 0,
    createdAt: 1_700_000_000_000,
    updatedAt: 1_700_000_000_000,
    finishedAt: null,
    ...overrides,
  };
}

describe("Team concept descriptions and glossary", () => {
  test("pipeline guide follows template selection, list labels autonomy clearly and guide jumps to Verify", async () => {
    const row = missionSummary();
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [row] },
      routes: { "/mission/list": { missions: [row] } },
    });
    const app = await openForge(mock, { platform: "macos" });
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-team");
    await app.press("id:mission-new");
    await app.waitFor("id:mission-pipeline-guide");

    // Default 标准 pipeline shows its stage flow and summary.
    expect(textIncludes(app, "计划 → 执行 → 验证 → 交付")).toBe(true);
    expect(textIncludes(app, "流程模板")).toBe(true);
    expect(textIncludes(app, "确认频率")).toBe(true);

    // Switching to 完整 updates the inline guide immediately.
    await app.press("id:mission-pipeline-full");
    await app.waitUntil(() => textIncludes(app, "需求 → 计划 → 执行 → 验证 → 交付 → 复盘"));

    // Task list shows 自治 L3 (not bare L3 which looks like verification level).
    expect(textIncludes(app, "自治 L3")).toBe(true);

    // Open concept guide -> inspect autonomy and verify tabs.
    await app.press("id:mission-guide-trigger");
    await app.waitFor("id:team-concepts-panel");
    await app.press("id:concepts-tab-confirm");
    await app.waitFor("text:默认自治度 L3");
    expect(textIncludes(app, "禁自触发")).toBe(true);

    await app.press("id:concepts-tab-verify");
    await waitText(app, "关于任务卡上的「验证要求 L1–L5」（verifyLevel）：");
    await app.press("id:concepts-tab-pipeline");
    await waitText(app, "门禁如何工作：");
    expect(textIncludes(app, "合并时已逐个通过各自 verifyLevel")).toBe(true);
    expect(textIncludes(app, "绝不静默放行")).toBe(true);
    await app.press("id:concepts-tab-verify");
    await app.waitFor("id:concepts-go-verify");
    await app.press("id:concepts-go-verify");

    // Jumps to Verify page with L1–L5 comparison table and closes glossary.
    await app.waitUntil(() => !app.shows("id:team-concepts-panel"));
    await app.waitFor("id:verify-level-guide-list");
    expect(textIncludes(app, "集成 / 形式化验证")).toBe(true);
  });

  test("Verify page level rows switch level and its 图例 opens directly on verify tab", async () => {
    const mock = createForgeMock({ bootstrap: { projects: [PROJECT] } });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-verify");
    await app.waitFor("id:verify-level-guide-list");

    expect(textIncludes(app, "L2 · 类型/lint + 测试 · 优先使用")).toBe(true);
    await app.press("id:verify-level-row-L4");
    await app.waitUntil(() => textIncludes(app, "L4 · 集成 / 形式化验证 · 优先使用"));

    await app.press("id:verify-guide-trigger");
    await app.waitFor("id:team-concepts-panel");
    await waitText(app, "关于任务卡上的「验证要求 L1–L5」（verifyLevel）：");
    await app.press("id:team-concepts-close");
    await app.waitUntil(() => !app.shows("id:team-concepts-panel"));
  });

  test("Settings Team concept popover opens above settings dialog", async () => {
    const mock = createForgeMock({ bootstrap: { projects: [PROJECT] } });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.press("id:settings-tab-team");
    await app.waitFor("id:settings-team-concepts-trigger");
    await app.press("id:settings-team-concepts-trigger");
    await app.waitFor("id:team-concepts-panel");
    expect(app.shows("id:settings-close")).toBe(true);
    await app.press("id:team-concepts-close");
    await app.waitUntil(() => !app.shows("id:team-concepts-panel"));
  });
});
