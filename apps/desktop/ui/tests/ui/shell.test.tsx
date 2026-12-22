import { describe, expect, test } from "nsh/test";
import {
  DEFAULT_UI_SETTINGS,
  createForgeMock,
  openForge,
  textIncludes,
  waitText,
} from "../support/forgeMock";

const EMPTY_OBSERVABILITY = {
  summary: {
    runs: 0,
    costUsd: 0,
    inputTokens: 0,
    outputTokens: 0,
    cacheReadTokens: 0,
    cacheWriteTokens: 0,
    reasoningTokens: 0,
    totalTokens: 0,
    cacheHitRate: 0,
    modelRequests: 0,
    modelInferenceWallMs: 0,
    toolCalls: 0,
    failedToolCalls: 0,
    duplicateFileReads: 0,
    duplicateCommands: 0,
    editConflicts: 0,
    filesChanged: 0,
    resourceWaitMs: 0,
  },
  runs: [],
  selectedRunId: null,
  requests: [],
};

function emptyPageRoutes(): Record<string, any> {
  return {
    "/observability": EMPTY_OBSERVABILITY,
    "/knowledge": { items: [], experiences: [] },
    "/mcp/servers": { servers: [] },
    "/lab/candidates": { candidates: [] },
    "/lab/releases": { bundles: [], active: [] },
    "/fabric/snapshots": { snapshots: [] },
    "/fabric/layers": { layers: [] },
    "/evolution/opportunities": { opportunities: [] },
    "/evolution/proposals": { proposals: [] },
    "/evolution/experiments": { experiments: [] },
    "/evolution/active": { active: [] },
    "/evolution/promotions": { promotions: [] },
    "/evolution/effectiveness": { rows: [] },
    "/evolution/scan": { opportunities: [] },
  };
}

async function openShell(routes: Record<string, any> = {}, bootstrap: Record<string, any> = {}) {
  const mock = createForgeMock({ bootstrap, routes: { ...emptyPageRoutes(), ...routes } });
  const app = await openForge(mock);
  await waitText(app, "今天想让 Forge 做什么？");
  return { mock, app };
}

describe("App shell and navigation", () => {
  test("renders the workbench with sidebar groups and chat empty state", async () => {
    const { mock, app } = await openShell();
    expect(textIncludes(app, "Forge")).toBe(true);
    expect(textIncludes(app, "工作台")).toBe(true);
    expect(textIncludes(app, "今天想让 Forge 做什么？")).toBe(true);
    expect(textIncludes(app, "还没有对话任务，发送一个任务开始使用。")).toBe(true);
    for (const label of ["对话", "任务", "团队", "验证", "记忆", "工程", "技能", "成本", "Git", "工作区", "代码图", "进化", "进化中心", "实验室", "实验发布"]) {
      expect(textIncludes(app, label)).toBe(true);
    }
    expect(textIncludes(app, "后端未连接")).toBe(false);
    expect(mock.count("/bootstrap")).toBe(1);
  });

  test("every sidebar page renders its empty state", async () => {
    const { app } = await openShell();
    const steps: [string, string][] = [
      ["runs", "还没有任务记录"],
      ["team", "先在下方输入框选择项目"],
      ["verify", "在顶部选择项目后即可运行验证"],
      ["knowledge", "还没有知识条目"],
      ["skills", "0 个技能 · 内置 + 数据目录覆盖"],
      ["cost", "总览 · 最近 0 次运行"],
      ["git", "先在对话页选择项目，再查看该项目的 Git 状态"],
      ["fabric", "还没有虚拟层"],
      ["graph", "符号搜索"],
      ["evolution", "还没有改进机会"],
      ["lab", "还没有候选"],
      ["chat", "今天想让 Forge 做什么？"],
    ];
    for (const [nav, marker] of steps) {
      await app.press("id:nav-" + nav);
      await waitText(app, marker);
    }
  });
});

describe("Settings dialog", () => {
  test("opens on the general tab, switches tabs and closes", async () => {
    const { mock, app } = await openShell();
    await app.press("id:settings-open");
    await waitText(app, "外观");
    expect(textIncludes(app, "模型与供应商")).toBe(true);
    expect(textIncludes(app, "团队默认")).toBe(true);
    expect(textIncludes(app, "数据与关于")).toBe(true);
    expect(mock.count("/mcp/servers")).toBeGreaterThan(0);

    await app.press("id:settings-tab-models");
    await waitText(app, "模型供应商 Provider");
    await app.press("id:settings-tab-team");
    await waitText(app, "团队执行默认值");
    await waitText(app, "每个写任务完成后自动验证");
    expect(app.shows("id:settings-team-verify-nodes")).toBe(true);
    await app.press("id:settings-tab-data");
    await waitText(app, "存储位置");
    expect(textIncludes(app, "桌面端版本")).toBe(true);
    await app.press("id:settings-tab-general");
    await waitText(app, "外观");

    await app.press("id:settings-close");
    await app.waitUntil(() => !app.shows("id:settings-close"));
    expect(textIncludes(app, "团队执行默认值")).toBe(false);
  });

  test("saves the edited draft and applies the patched settings", async () => {
    const { mock, app } = await openShell({
      "/settings": (body: any) => ({
        settings: { ...DEFAULT_UI_SETTINGS, ...body },
        models: [],
        providers: [],
      }),
    });
    await app.press("id:settings-open");
    await waitText(app, "外观");
    await app.press("id:settings-context-mode-on");
    await app.press("id:settings-theme-dark");
    await app.press("id:settings-save");
    await app.waitUntil(() => mock.count("/settings") >= 1);
    const body = mock.last("/settings")!.body;
    expect(body.contextMode).toBe(true);
    expect(body.theme).toBe("dark");
    expect(body.model).toBe("auto");
    expect(body.thinkingLevel).toBe("medium");
    expect(body.sandboxTier).toBe("workspace");
    expect(body.teamMaxAgents).toBe(2);
    expect(body.teamVerifyLevel).toBe("none");
    expect(body.teamVerifyNodes).toBe("none");
    await app.waitUntil(() => !app.shows("id:settings-close"));
  });
});

describe("Onboarding dialog", () => {
  test("auto-opens on first run, walks all steps and saves onboardingDone", async () => {
    const { mock, app } = await openShell(
      { "/settings": (body: any) => ({ settings: { ...DEFAULT_UI_SETTINGS, ...body } }) },
      { settings: { onboardingDone: false } },
    );
    await waitText(app, "欢迎使用 Forge");
    expect(textIncludes(app, "第 1 / 3 步")).toBe(true);
    expect(textIncludes(app, "跳过引导")).toBe(true);
    await app.press("id:onboarding-next");
    await waitText(app, "连接工作区与运行时");
    expect(textIncludes(app, "第 2 / 3 步")).toBe(true);
    await app.press("id:onboarding-next");
    await waitText(app, "开始第一个任务");
    expect(textIncludes(app, "第 3 / 3 步")).toBe(true);
    await app.press("id:onboarding-done");
    await app.waitUntil(() => mock.count("/settings") >= 1);
    expect(mock.last("/settings")!.body.onboardingDone).toBe(true);
    await app.waitUntil(() => !textIncludes(app, "跳过引导"));
  });

  test("skip closes the dialog and records onboardingDone", async () => {
    const { mock, app } = await openShell(
      { "/settings": (body: any) => ({ settings: { ...DEFAULT_UI_SETTINGS, ...body } }) },
      { settings: { onboardingDone: false } },
    );
    await waitText(app, "欢迎使用 Forge");
    await app.press("id:onboarding-skip");
    await app.waitUntil(() => mock.count("/settings") >= 1);
    expect(mock.last("/settings")!.body.onboardingDone).toBe(true);
    await app.waitUntil(() => !textIncludes(app, "跳过引导"));
  });

  test("does not auto-open when onboarding is already done", async () => {
    const { app } = await openShell();
    await app.wait(80);
    expect(textIncludes(app, "欢迎使用 Forge")).toBe(false);
    // Can still be reopened from the top bar.
    await app.press("id:onboarding-open");
    await waitText(app, "欢迎使用 Forge");
    await app.press("id:onboarding-skip");
    await app.waitUntil(() => !textIncludes(app, "跳过引导"));
  });
});
