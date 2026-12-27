import { describe, expect, test } from "nsh/test";
import { createForgeMock, type MockRoutes, evolutionRoutes, openForge, textIncludes, waitText } from "../support/forgeMock";

const INSIGHTS_RESULT = {
  summary: "历史任务中重复读取偏高，上下文预算可以收紧。",
  findings: [
    {
      area: "performance",
      priority: "high",
      title: "减少重复读文件",
      evidence: "最近 20 次运行中重复读取 12 次",
      suggestion: "先索引再读取，避免同一文件重复整读",
      targetKind: "knowledge",
      rule: "同一文件避免重复整读",
    },
    {
      area: "context",
      priority: "medium",
      title: "收紧上下文预算",
      evidence: "平均输入 token 超过 9000",
      suggestion: "把上下文预算降到 4500",
      targetKind: "context_policy",
      config: { max_total_tokens: 4500 },
    },
  ],
  analyzed: { runs: 20, missions: 3, observations: 2, truncated: false },
  generatedAt: 1_700_000_000_000,
};

async function openEvolution(routes: MockRoutes) {
  const mock = createForgeMock({ routes });
  const app = await openForge(mock);
  await waitText(app, "今天想让 Forge 做什么？");
  await app.press("id:settings-open");
  await app.waitFor("id:settings-tab-evolution");
  await app.press("id:settings-tab-evolution");
  await waitText(app, "分析历史任务");
  return { mock, app };
}

describe("Evolution Center AI insights", () => {
  test("analyzes historical tasks and renders structured findings", async () => {
    const { mock, app } = await openEvolution(
      evolutionRoutes({
        "/evolution/insights/analyze": INSIGHTS_RESULT,
        "/evolution/insights/apply": {
          created: [{ index: 0, id: "prop-ai-1", targetKind: "knowledge", title: "减少重复读文件" }],
          skipped: [],
        },
      }),
    );
    expect(app.shows("id:evolution-insights")).toBe(true);
    await app.press("id:evolution-insights-analyze");
    await app.waitUntil(() => mock.count("/evolution/insights/analyze") >= 1);
    expect(mock.last("/evolution/insights/analyze")!.body).toEqual({ limit: 20 });
    await waitText(app, "历史任务中重复读取偏高，上下文预算可以收紧。");
    await waitText(app, "减少重复读文件");
    expect(textIncludes(app, "已分析 20 个运行 · 3 个 Mission · 2 类观测")).toBe(true);
    expect(app.shows("id:insight-card-0")).toBe(true);
    expect(app.shows("id:insight-card-1")).toBe(true);
    await waitText(app, "证据：最近 20 次运行中重复读取 12 次");
    await waitText(app, "建议：先索引再读取，避免同一文件重复整读");
    expect(app.texts()).toContain("高优先");
    expect(app.texts()).toContain("性能");
    expect(textIncludes(app, "将生成：知识")).toBe(true);
    expect(textIncludes(app, "将生成：上下文策略")).toBe(true);

    const proposalsBefore = mock.count("/evolution/proposals");
    await app.press("id:insight-apply-0");
    await app.waitUntil(() => mock.count("/evolution/insights/apply") >= 1);
    const applyBody = mock.last("/evolution/insights/apply")!.body;
    expect(applyBody.findings.length).toBe(1);
    expect(applyBody.findings[0].title).toBe("减少重复读文件");
    await waitText(app, "已生成待审提案：减少重复读文件");
    await app.waitUntil(() => !app.shows("id:insight-apply-0"));
    await waitText(app, "已生成待审提案");
    await app.waitUntil(() => mock.count("/evolution/proposals") > proposalsBefore);
  });

  test("applies all pending findings at once and marks them created", async () => {
    const { mock, app } = await openEvolution(
      evolutionRoutes({
        "/evolution/insights/analyze": INSIGHTS_RESULT,
        "/evolution/insights/apply": {
          created: [
            { index: 0, id: "prop-ai-1", targetKind: "knowledge", title: "减少重复读文件" },
            { index: 1, id: "prop-ai-2", targetKind: "context_policy", title: "收紧上下文预算" },
          ],
          skipped: [],
        },
      }),
    );
    await app.press("id:evolution-insights-analyze");
    await waitText(app, "减少重复读文件");
    await app.press("id:evolution-insights-apply-all");
    await app.waitUntil(() => mock.count("/evolution/insights/apply") >= 1);
    const body = mock.last("/evolution/insights/apply")!.body;
    expect(body.findings.length).toBe(2);
    await waitText(app, "已生成 2 个待审提案");
    await app.waitUntil(() => !app.shows("id:insight-apply-0") && !app.shows("id:insight-apply-1"));
  });

  test("shows an error notice when analysis fails and can clear results", async () => {
    const { mock, app } = await openEvolution(
      evolutionRoutes({
        "/evolution/insights/analyze": () => Promise.reject(new Error("model unavailable")),
      }),
    );
    await app.press("id:evolution-insights-analyze");
    await waitText(app, "AI 分析历史任务失败: Error: model unavailable");
    expect(app.shows("id:insight-card-0")).toBe(false);

    mock.set("/evolution/insights/analyze", INSIGHTS_RESULT);
    await app.press("id:evolution-insights-analyze");
    await waitText(app, "减少重复读文件");
    await app.press("id:evolution-insights-clear");
    await app.waitUntil(() => !app.shows("id:insight-card-0"));
  });
});
