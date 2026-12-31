import type { RunDetail, SkillInfo } from "../../src/types";
import { describe, expect, test, type App } from "nsh/test";
import {
  createForgeMock,
  evolutionRoutes,
  openForge,
  textIncludes,
  waitText,
} from "../support/forgeMock";

const PROJECT = {
  id: "proj-1",
  name: "Forge",
  root: "/tmp/forge-project",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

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

const GIT_STATUS = {
  branch: "main",
  upstream: "origin/main",
  ahead: 1,
  behind: 0,
  truncated: false,
  files: [
    {
      path: "src/a.ts",
      oldPath: null,
      index: "M",
      worktree: "",
      status: "M",
      staged: true,
      unstaged: false,
      untracked: false,
    },
    {
      path: "src/b.ts",
      oldPath: null,
      index: "?",
      worktree: "?",
      status: "??",
      staged: false,
      unstaged: true,
      untracked: true,
    },
  ],
};

const RUN_ROW = {
  id: "run-1",
  threadId: "thread-1",
  projectId: "proj-1",
  project: "Forge",
  request: "修复登录页",
  status: "completed",
  strategy: "focused",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_002_500,
};

const DIFF_TEXT = ["--- /dev/null", "+++ b/src/login.tsx", "@@ -0,0 +1,2 @@", "+line one", "+line two"].join("\n");

function runDetail(overrides: Partial<RunDetail> = {}): RunDetail {
  return {
    run: {
      id: "run-1",
      projectId: "proj-1",
      request: "修复登录页",
      status: "completed",
      strategy: "focused",
      createdAt: 1_700_000_000_000,
      updatedAt: 1_700_000_002_500,
      threadId: "thread-1",
      transcriptError: null,
      model: "magpie / flash",
    },
    events: [],
    report: null,
    toolCalls: [
      {
        id: "tc-1",
        toolCallId: "call-1",
        name: "write_file",
        argSummary: "src/login.tsx · 1 edit",
        args: {},
        success: true,
        durationMs: 10,
        createdAt: 1_700_000_001_000,
        output: "",
        diff: DIFF_TEXT,
        diffTruncated: false,
        path: "src/login.tsx",
        error: "",
      },
    ],
    files: [{ path: "src/login.tsx", tool: "write_file" }],
    verification: [{ outcome: "passed", level: "L2", result: {} }],
    plan: {
      revision: 1,
      plan: {
        objective: "修复登录页",
        acceptanceCriteria: [{ id: "a1", description: "登录页样式修复" }],
      },
    },
    attachments: [],
    transcript: "done",
    segments: [{ type: "text", text: "done" }],
    threadId: "thread-1",
    usage: { total: 1500, costUsd: 0.012, input: 1000, output: 500, cacheRead: 0, cacheWrite: 0 },
    contextUsage: null,
    model: "magpie / flash",
    skills: [],
    ...overrides,
  };
}

const OBSERVABILITY_EMPTY = {
  summary: {
    runs: 0, costUsd: 0, inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, cacheWriteTokens: 0,
    reasoningTokens: 0, totalTokens: 0, cacheHitRate: 0, modelRequests: 0, modelInferenceWallMs: 0,
    toolCalls: 0, failedToolCalls: 0, duplicateFileReads: 0, duplicateCommands: 0, editConflicts: 0,
    filesChanged: 0, resourceWaitMs: 0,
  },
  runs: [],
  selectedRunId: null,
  requests: [],
};

const COST_RUN = {
  runId: "run-1", projectId: "proj-1", project: "Forge", request: "修复登录页", status: "completed",
  createdAt: 1_700_000_000_000, updatedAt: 1_700_000_500_000, model: "magpie/flash",
  modelRef: { provider: "magpie", id: "flash" }, agentId: null, wallMs: 5000, modelRequests: 2,
  modelInferenceWallMs: 2400, inputTokens: 1200, outputTokens: 300, cacheReadTokens: 800,
  cacheWriteTokens: 100, reasoningTokens: 50, cacheHitRate: 0.64, costUsd: 0.0123, toolCalls: 5,
  failedToolCalls: 1, duplicateFileReads: 2, duplicateCommands: 1, editConflicts: 0,
  filesChanged: 3, resourceWaitMs: 400, verificationOutcomes: ["passed"],
  outputBreakdown: { toolCallTokens: 100, codeTokens: 150, explanationTokens: 40, otherTokens: 10 },
};

async function openChatPanel(app: App): Promise<void> {
  if (!app.shows("id:right-panel-task")) await app.press("id:toggle-inspector");
  await app.waitFor("id:right-panel-task");
}

describe("page-scoped right panels", () => {
  test("pages without a dedicated panel render full width", async () => {
    const mock = createForgeMock({
      routes: {
        "/observability": OBSERVABILITY_EMPTY,
        "/knowledge": { items: [], experiences: [], instructions: [], playbook: null, lastManifest: null },
        "/lab/candidates": { candidates: [] },
        "/lab/releases": { bundles: [], active: [] },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    // Empty chat without a project has no right panel at all.
    expect(app.shows("id:right-panel-task")).toBe(false);
    expect(app.shows("id:right-panel-close")).toBe(false);
    await app.press("id:execution-team");
    await app.waitFor("id:mission-pipeline-cycle");
    expect(app.shows("id:right-panel-close")).toBe(false);
    for (const nav of ["verify", "graph"]) {
      await app.press("id:nav-" + nav);
      await app.wait(60);
      expect(app.shows("id:right-panel-close")).toBe(false);
    }
    await app.press("id:runs-open-all");
    await app.wait(60);
    expect(app.shows("id:right-panel-close")).toBe(false);
  });

  test("chat with a project starts collapsed and opens to project tree with tab switching and close/reopen", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { projectId: "proj-1" } },
      routes: {
        "/project/tree": { files: ["README.md", "src/app.ts"], truncated: false },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    expect(app.shows("id:right-panel-task")).toBe(false);
    await app.press("id:toggle-inspector");
    await app.waitFor("id:right-panel-task");
    await waitText(app, "README.md");
    expect(app.shows("id:right-panel-task")).toBe(true);
    expect(mock.last("/project/tree")!.body).toEqual({ projectId: PROJECT.id, workspace: "/tmp/forge-project" });

    // Explicitly choosing 任务 shows the empty hint and can jump back to the tree.
    await app.press("id:inspector-tab-overview");
    await waitText(app, "发送任务后，这里会显示任务状态");
    expect(app.shows("id:cockpit-open-tree")).toBe(true);
    await app.press("id:cockpit-open-tree");
    await app.waitUntil(() => app.shows("id:inspector-tab-tree"));
    await waitText(app, "README.md");

    // Closing the chat panel removes it; the header toggle brings it back.
    await app.press("id:right-panel-close");
    await app.waitUntil(() => !app.shows("id:right-panel-task"));
    await app.press("id:toggle-inspector");
    await app.waitUntil(() => app.shows("id:right-panel-task"));
  });

  test("project tree falls back to built-in icons when the icon pack fails to load", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { projectId: "proj-1" } },
      routes: {
        "/project/tree": { files: ["README.md", "src/app.ts"], truncated: false },
        "/file-icons": () => {
          throw new Error("pack missing");
        },
      },
    });
    const app = await openForge(mock);
    await openChatPanel(app);
    await waitText(app, "README.md");
    await app.waitUntil(() => mock.count("/file-icons") === 1);
    expect(app.shows("id:tree-icon-README.md")).toBe(true);
    expect(app.shows("id:tree-icon-src")).toBe(true);
    // Folders still toggle while the pack is unavailable.
    await app.press("label:文件夹 src");
    await app.waitUntil(() => !app.shows("id:tree-icon-src/app.ts"));
    await app.press("label:文件夹 src");
    await app.waitUntil(() => app.shows("id:tree-icon-src/app.ts"));
  });

  test("project tree loads the icon resource pack and keeps folder toggles working", async () => {
    const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M1 1h8"/></svg>';
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { projectId: "proj-1" } },
      routes: {
        "/project/tree": { files: ["README.md", "src/app.ts", "src/lib.rs"], truncated: false },
        "/file-icons": {
          defaults: { file: "file", folder: "folder", folderExpanded: "folder-open" },
          fileNames: { "README.md": "readme" },
          fileExtensions: { ts: "typescript", rs: "rust" },
          folderNames: { src: "folder-src" },
          folderNamesExpanded: { src: "folder-src-open" },
          icons: {
            file: svg,
            folder: svg,
            "folder-open": svg,
            readme: svg,
            typescript: svg,
            rust: svg,
            "folder-src": svg,
            "folder-src-open": svg,
          },
        },
      },
    });
    const app = await openForge(mock);
    await openChatPanel(app);
    await waitText(app, "README.md");
    await app.waitUntil(() => mock.count("/file-icons") === 1);
    expect(app.shows("id:tree-icon-README.md")).toBe(true);
    expect(app.shows("id:tree-icon-src")).toBe(true);
    expect(app.shows("id:tree-icon-src/app.ts")).toBe(true);
    expect(app.shows("id:tree-icon-src/lib.rs")).toBe(true);
    await app.press("label:文件夹 src");
    await app.waitUntil(() => !app.shows("id:tree-icon-src/app.ts"));
    await app.press("label:文件夹 src");
    await app.waitUntil(() => app.shows("id:tree-icon-src/app.ts"));
  });

  test("task cockpit shows status, acceptance, files, attention and totals; cost link opens the cost panel", async () => {
    const mock = createForgeMock({
      bootstrap: {
        projects: [PROJECT],
        runs: [RUN_ROW],
        settings: { projectId: "proj-1" },
      },
      routes: {
        "/events": () => runDetail(),
        "/observability": (body) => ({
          ...OBSERVABILITY_EMPTY,
          runs: [COST_RUN],
          selectedRunId: body && body.run_id ? body.run_id : null,
        }),
      },
    });
    const app = await openForge(mock);
    await openChatPanel(app);
    await waitText(app, "修复登录页");
    await app.press("id:task-open-thread-1");
    await waitText(app, "计划与验收");
    expect(mock.last("/events")!.body).toEqual({ run_id: "run-1" });

    expect(app.shows("id:right-panel-task")).toBe(true);
    expect(app.texts()).toContain("已完成");
    expect(textIncludes(app, "验证 通过")).toBe(true);
    expect(textIncludes(app, "1 轮")).toBe(true);
    expect(textIncludes(app, "1/1")).toBe(true);
    expect(textIncludes(app, "登录页样式修复")).toBe(true);
    expect(textIncludes(app, "修改文件")).toBe(true);
    expect(textIncludes(app, "1 个")).toBe(true);
    expect(textIncludes(app, "src/login.tsx")).toBe(true);
    expect(textIncludes(app, "+2")).toBe(true);
    expect(textIncludes(app, "本任务合计")).toBe(true);
    expect(textIncludes(app, "1 轮 · 1 次工具 · 1.5K tokens · $0.01 · 2.5s")).toBe(true);
    // Vanity sections from the old overview are gone.
    expect(textIncludes(app, "调用过的工具")).toBe(false);
    expect(textIncludes(app, "启用的 Skill / Codegraph")).toBe(false);

    await app.press("id:cockpit-open-cost");
    await app.waitFor("id:settings-modal");
    await waitText(app, "用量与成本");
    await app.waitUntil(() => mock.count("/observability") >= 1);
    expect(mock.last("/observability")!.body).toEqual({ run_id: "run-1" });
    await app.waitFor("id:cost-inline-detail");
    expect(app.shows("id:right-panel-cost")).toBe(false);

    await app.press("id:settings-close");
    await app.waitUntil(() => !app.shows("id:settings-close"));
    expect(app.shows("id:right-panel-task")).toBe(true);
  });

  test("task cockpit attention reports failed verification and failed tools", async () => {
    const failedCall = {
      id: "tc-2",
      toolCallId: "call-2",
      name: "edit_file",
      argSummary: "src/login.tsx",
      args: {},
      success: false,
      durationMs: 5,
      createdAt: 1_700_000_001_000,
      output: "",
      diff: "",
      diffTruncated: false,
      path: "src/login.tsx",
      error: "EDIT_CONFLICT",
    };
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], runs: [RUN_ROW], settings: { projectId: "proj-1" } },
      routes: {
        "/events": () => runDetail({
          toolCalls: [runDetail().toolCalls[0], failedCall],
          verification: [{ outcome: "failed", level: "L2", result: null }],
        }),
      },
    });
    const app = await openForge(mock);
    await openChatPanel(app);
    await waitText(app, "修复登录页");
    await app.press("id:task-open-thread-1");
    await waitText(app, "需要处理");
    expect(textIncludes(app, "验证未通过（L2）")).toBe(true);
    expect(textIncludes(app, "1 个工具调用失败")).toBe(true);
    expect(textIncludes(app, "edit_file")).toBe(true);
    expect(textIncludes(app, "验证 失败")).toBe(true);
    await waitText(app, "验证详情不可用");
    await app.press("id:nav-verify");
    await app.waitFor("id:verify-level-guide-list");
    await waitText(app, "验证详情不可用");
  });

  test("evolution settings section expands one proposal detail inline at a time", async () => {
    const mock = createForgeMock({ routes: evolutionRoutes() });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.waitFor("id:settings-tab-evolution");
    await app.press("id:settings-tab-evolution");
    await waitText(app, "复用重复命令的结果");
    expect(app.shows("id:evolution-inline-detail")).toBe(false);

    await app.press("id:select-proposal-prop-skill-1");
    await app.waitFor("id:evolution-inline-detail");
    await waitText(app, "observes successful_strategy");
    expect(textIncludes(app, "技能 evolved-successful-strategy")).toBe(true);
    expect(textIncludes(app, "还没有实验")).toBe(true);
    expect(textIncludes(app, "元数据")).toBe(true);

    await app.press("id:select-proposal-prop-config-1");
    await waitText(app, "observes repeated_file_read");
    await waitText(app, "实验证据");
    expect(textIncludes(app, "f1 · baseline · 通过 · 1000 ms")).toBe(true);
    expect(textIncludes(app, "改善")).toBe(true);
    expect(textIncludes(app, "observes successful_strategy")).toBe(false);

    await app.press("id:evolution-detail-close");
    await app.waitUntil(() => !app.shows("id:evolution-inline-detail"));
    expect(app.shows("id:right-panel-evolution")).toBe(false);
  });

  test("skills settings section previews selected skill inline", async () => {
    const mock = createForgeMock({ routes: { "/skills": { skills: SKILLS } } });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.waitFor("id:settings-tab-skills");
    await app.press("id:settings-tab-skills");
    await app.waitFor("id:skill-detail-review-changes");
    expect(app.texts("id:skill-detail-phase-values").join(" ")).toContain("review · 评审");
    expect(app.texts("id:skill-detail-review-changes").join(" ")).toContain("read_file");
    expect(textIncludes(app, "上下文上限：500 tokens")).toBe(true);
    expect(textIncludes(app, "完整内容")).toBe(true);
    expect(app.shows("id:right-panel-skills")).toBe(false);

    await app.press("id:skill-select-my-overlay");
    await app.waitFor("id:skill-detail-my-overlay");
    await app.waitUntil(() => app.texts("id:skill-detail-phase-values").join(" ").includes("所有阶段"));
    expect(app.shows("id:skill-tools-none")).toBe(true);
    expect(textIncludes(app, "read_file")).toBe(false);
    expect(textIncludes(app, "上下文上限：600 tokens")).toBe(true);
    expect(textIncludes(app, "上下文上限：500 tokens")).toBe(false);
  });

  test("git right panel hosts the commit composer and staged file summary", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { projectId: "proj-1" } },
      routes: {
        "/git/status": GIT_STATUS,
        "/git/stage": (body) => ({ ok: true, stage: body.stage, count: "paths" in body ? body.paths.length : 1 }),
        "/git/commit": { ok: true, output: "abc1234 feat\n" },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-git");
    await waitText(app, "提交");
    expect(app.shows("id:right-panel-git")).toBe(true);
    expect(textIncludes(app, "已暂存文件")).toBe(true);
    expect(textIncludes(app, "还有 1 个未暂存的变更不会进入本次提交")).toBe(true);
    expect(app.shows("id:git-commit-message")).toBe(true);
    expect(app.enabled("id:git-commit")).toBe(false);

    await app.press("id:right-panel-close");
    await app.waitUntil(() => !app.shows("id:right-panel-git"));
    expect(app.shows("id:git-commit")).toBe(false);
    await app.press("id:toggle-right-panel-git");
    await app.waitUntil(() => app.shows("id:right-panel-git"));
    expect(app.shows("id:git-commit-message")).toBe(true);
  });

  test("cost settings section fills inline run detail when a run is clicked", async () => {
    const mock = createForgeMock({
      routes: {
        "/observability": (body) => ({
          ...OBSERVABILITY_EMPTY,
          runs: [
            {
              runId: "run-1", projectId: "p1", project: "Forge", request: "修复登录页样式", status: "completed",
              createdAt: 1_700_000_000_000, updatedAt: 1_700_000_500_000, model: "magpie/flash",
              modelRef: { provider: "magpie", id: "flash" }, agentId: null, wallMs: 5000, modelRequests: 2,
              modelInferenceWallMs: 2400, inputTokens: 1200, outputTokens: 300, cacheReadTokens: 800,
              cacheWriteTokens: 100, reasoningTokens: 50, cacheHitRate: 0.64, costUsd: 0.0123, toolCalls: 5,
              failedToolCalls: 1, duplicateFileReads: 2, duplicateCommands: 1, editConflicts: 0,
              filesChanged: 3, resourceWaitMs: 400, verificationOutcomes: ["passed"],
              outputBreakdown: { toolCallTokens: 100, codeTokens: 150, explanationTokens: 40, otherTokens: 10 },
            },
          ],
          selectedRunId: body && body.run_id === "run-1" ? "run-1" : null,
          requests:
            body && body.run_id === "run-1"
              ? [
                  {
                    requestId: "req-1", model: "magpie/flash", startedAtMs: 1, totalMs: 900, firstTokenMs: 120,
                    generationMs: 700, inputTokens: 600, outputTokens: 150, cacheReadTokens: 400,
                    cacheWriteTokens: 50, reasoningTokens: 20, toolCallCount: 2, stopReason: "stop",
                    outputBreakdown: { toolCallTokens: 50, codeTokens: 70, explanationTokens: 20, otherTokens: 10 },
                  },
                ]
              : [],
        }),
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.waitFor("id:settings-tab-cost");
    await app.press("id:settings-tab-cost");
    await app.waitFor("id:obs-run-run-1");
    expect(app.shows("id:cost-inline-detail")).toBe(false);
    await app.press("id:obs-run-run-1");
    await waitText(app, "req-1");
    expect(textIncludes(app, "输出构成")).toBe(true);
    expect(textIncludes(app, "代码 150")).toBe(true);
    expect(app.shows("id:cost-inline-detail")).toBe(true);
    expect(app.shows("id:right-panel-cost")).toBe(false);
  });
});
