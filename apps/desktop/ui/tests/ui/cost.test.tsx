import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

const SUMMARY = {
  runs: 1,
  costUsd: 0.0123,
  inputTokens: 1200,
  outputTokens: 300,
  cacheReadTokens: 800,
  cacheWriteTokens: 100,
  reasoningTokens: 50,
  totalTokens: 1500,
  cacheHitRate: 0.64,
  modelRequests: 2,
  modelInferenceWallMs: 2400,
  toolCalls: 5,
  failedToolCalls: 1,
  duplicateFileReads: 2,
  duplicateCommands: 1,
  editConflicts: 0,
  filesChanged: 3,
  resourceWaitMs: 400,
};

const RUN = {
  runId: "run-1",
  projectId: "p1",
  project: "Forge",
  request: "修复登录页样式",
  status: "completed",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_500_000,
  model: "magpie / flash",
  modelRef: { provider: "magpie", id: "flash" },
  agentId: null,
  wallMs: 5000,
  modelRequests: 2,
  modelInferenceWallMs: 2400,
  inputTokens: 1200,
  outputTokens: 300,
  cacheReadTokens: 800,
  cacheWriteTokens: 100,
  reasoningTokens: 50,
  cacheHitRate: 0.64,
  costUsd: 0.0123,
  toolCalls: 5,
  failedToolCalls: 1,
  duplicateFileReads: 2,
  duplicateCommands: 1,
  editConflicts: 0,
  filesChanged: 3,
  resourceWaitMs: 400,
  verificationOutcomes: ["passed"],
  outputBreakdown: { toolCallTokens: 100, codeTokens: 150, explanationTokens: 40, otherTokens: 10 },
};

const REQUEST = {
  requestId: "req-1",
  model: "magpie/flash",
  startedAtMs: 1_700_000_000_000,
  totalMs: 900,
  firstTokenMs: 120,
  generationMs: 700,
  inputTokens: 600,
  outputTokens: 150,
  cacheReadTokens: 400,
  cacheWriteTokens: 50,
  reasoningTokens: 20,
  toolCallCount: 2,
  stopReason: "stop",
  outputBreakdown: { toolCallTokens: 50, codeTokens: 70, explanationTokens: 20, otherTokens: 10 },
};

describe("Cost & observability settings section", () => {
  test("shows aggregate metrics and switches to per-run request details", async () => {
    const mock = createForgeMock({
      routes: {
        "/observability": (body: any) => {
          const selected = body && body.run_id === "run-1";
          return {
            summary: SUMMARY,
            runs: [RUN],
            selectedRunId: selected ? "run-1" : null,
            requests: selected ? [REQUEST] : [],
          };
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.waitFor("id:settings-tab-cost");
    await app.press("id:settings-tab-cost");
    await waitText(app, "总览 · 最近 1 次运行");
    expect(app.texts()).toContain("总费用");
    expect(app.texts()).toContain("$0.01");
    expect(app.texts()).toContain("总 Tokens");
    expect(app.texts()).toContain("1.5K");
    expect(app.texts()).toContain("64.0%");
    await waitText(app, "修复登录页样式");
    expect(app.texts()).toContain("重复读 2");
    expect(app.texts()).toContain("失败工具 1");
    expect(app.shows("id:cost-inline-detail")).toBe(false);
    expect(mock.last("/observability")!.body).toEqual({});

    await app.press("id:obs-run-run-1");
    await app.waitFor("id:cost-inline-detail");
    await app.waitUntil(() => mock.count("/observability") >= 2);
    expect(mock.last("/observability")!.body).toEqual({ run_id: "run-1" });
    await waitText(app, "req-1");
    expect(app.texts()).toContain("magpie/flash");
    expect(app.texts()).toContain("输出构成");
    expect(app.texts()).toContain("代码 150");
    expect(app.texts()).toContain("入 600");
    expect(app.shows("id:right-panel-cost")).toBe(false);

    await app.press("id:cost-detail-close");
    await app.waitUntil(() => !app.shows("id:cost-inline-detail"));
  });
});
