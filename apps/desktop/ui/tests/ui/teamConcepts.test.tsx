import type { MissionSummary } from "../../src/types";
import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

const PROJECT = {
  id: "proj-1",
  name: "Forge",
  root: "/tmp/forge-project",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

function missionSummary(overrides: Partial<MissionSummary> = {}): MissionSummary {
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
  test("team execution dropdowns select and persist supervision and pipeline choices and Verify guide stays accessible", async () => {
    const row = missionSummary();
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [row], settings: { projectId: "proj-1", missionConfirmMode: "auto" } },
      routes: { "/mission/list": { missions: [row] } },
    });
    const app = await openForge(mock, { platform: "macos" });
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:execution-team");
    await app.waitFor("id:mission-pipeline-cycle");

    expect(textIncludes(app, "监管：全自动执行")).toBe(true);
    await app.press("id:mission-supervision-cycle");
    await app.waitFor("id:supervision-option-key");
    await app.press("id:supervision-option-key");
    await app.waitUntil(() => textIncludes(app, "监管：关键节点确认") && mock.count("/settings") >= 1);
    expect(mock.last("/settings")?.body.missionConfirmMode).toBe("key");

    await app.press("id:mission-supervision-cycle");
    await app.waitFor("id:supervision-option-strict");
    await app.press("id:supervision-option-strict");
    await app.waitUntil(() => textIncludes(app, "监管：逐步确认"));
    expect(mock.last("/settings")?.body.missionConfirmMode).toBe("strict");

    await app.press("id:mission-pipeline-cycle");
    await app.waitFor("id:pipeline-option-bugfix");
    await app.press("id:pipeline-option-bugfix");
    await app.waitUntil(() => textIncludes(app, "模式：修复"));

    expect(app.shows("id:nav-verify")).toBe(false);
    await app.press("id:nav-graph");
    await app.waitFor("id:code-map-refresh", { timeout: 2000 });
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
    await app.press("id:concepts-tab-verify");
    await waitText(app, "关于任务卡上的「验证要求 L1–L5」：");
    await app.press("id:team-concepts-close");
    await app.waitUntil(() => !app.shows("id:team-concepts-panel"));
  });
});
