import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

const PROJECT = {
  id: "proj-1",
  name: "Forge",
  root: "/tmp/forge-project",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

const RUN_ROW = {
  id: "run-1",
  threadId: "thread-1",
  projectId: "proj-1",
  project: "Forge",
  request: "请问我一个问题",
  status: "executing",
  strategy: "focused",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_002_500,
};

const RUN_DETAIL = {
  run: {
    id: "run-1",
    projectId: "proj-1",
    request: "请问我一个问题",
    status: "executing",
    strategy: "focused",
    createdAt: 1_700_000_000_000,
    updatedAt: 1_700_000_002_500,
    threadId: "thread-1",
    transcriptError: null,
    model: "magpie / flash",
  },
  events: [],
  report: null,
  toolCalls: [],
  files: [],
  verification: [],
  plan: null,
  attachments: [],
  transcript: "",
  segments: [],
  threadId: "thread-1",
  usage: null,
  contextUsage: null,
  model: "magpie / flash",
  skills: [],
};

async function openPendingQuestion(question: Record<string, unknown>) {
  let pendingQuestion: Record<string, unknown> | null = question;
  const mock = createForgeMock({
    bootstrap: { projects: [PROJECT], runs: [RUN_ROW], settings: { projectId: "proj-1" } },
    routes: {
      "/events": RUN_DETAIL,
      "/project/tree": { files: [], truncated: false },
      "/live": () => ({
        runs: {
          "run-1": {
            running: true,
            status: "正在调用模型",
            text: "",
            segments: [],
            tools: [],
            error: null,
            usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0, costUsd: 0 },
            model: "magpie / flash",
            sessionId: "session-1",
            threadId: "thread-1",
            startedAt: 1,
            finishedAt: null,
            elapsedMs: 1,
            pendingApproval: null,
            pendingQuestion,
            pendingPlan: null,
          },
        },
      }),
      "/answer": () => {
        pendingQuestion = null;
        return { ok: true };
      },
    },
  });
  const app = await openForge(mock);
  await waitText(app, "请问我一个问题");
  await app.press("id:task-open-thread-1");
  await waitText(app, "你喜欢哪种方案？");
  return { app, mock };
}

describe("Chat composer interaction dock", () => {
  test("switching projects clears the chat and reopening history follows the task project", async () => {
    const project = { id: "proj-2", name: "Other", root: "/tmp/other" };
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT, project], runs: [RUN_ROW] },
      routes: {
        "/events": RUN_DETAIL,
        "/pick_project": { path: project.root },
        "/open_project": project,
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:task-open-thread-1");
    await app.press("id:task-open-thread-1");
    await app.waitUntil(() => mock.count("/events") === 1);
    await app.press("id:settings-open");
    await app.press("id:settings-switch-project");
    await app.waitUntil(() => mock.count("/bootstrap") === 2);
    await app.press("id:settings-close");
    await waitText(app, "Other");
    expect(mock.count("/settings")).toBe(0);
    expect(textIncludes(app, "今天想让 Forge 做什么？")).toBe(true);

    await app.press("id:task-open-thread-1");
    await app.waitUntil(() => mock.count("/settings") === 1);
    expect(mock.last("/settings")!.body.projectId).toBe(PROJECT.id);
    expect(textIncludes(app, "今天想让 Forge 做什么？")).toBe(false);
  });

  test("shows a pending ask_user question overlaid on the composer and posts the answer", async () => {
    const { app, mock } = await openPendingQuestion({
      id: "uq-1",
      question: "你喜欢哪种方案？",
      options: ["A", "B"],
      allowFreeText: true,
    });
    expect(textIncludes(app, "AI 在等你回答")).toBe(true);
    expect(app.shows("id:question-option-A")).toBe(true);
    expect(app.shows("id:question-input")).toBe(true);
    await app.press("id:question-option-A");
    await app.waitUntil(() => mock.count("/answer") >= 1);
    expect(mock.last("/answer")!.body).toEqual({ id: "uq-1", answer: "A" });
    await app.waitUntil(() => !textIncludes(app, "你喜欢哪种方案？"));
  });

  test("still accepts a custom typed answer when allowFreeText is false", async () => {
    const { app, mock } = await openPendingQuestion({
      id: "uq-2",
      question: "你喜欢哪种方案？",
      options: ["A", "B"],
      allowFreeText: false,
    });
    expect(app.shows("id:question-input")).toBe(true);
    await app.type("id:question-input", "我自己输入的方案");
    await app.press("id:question-answer");
    await app.waitUntil(() => mock.count("/answer") >= 1);
    expect(mock.last("/answer")!.body).toEqual({ id: "uq-2", answer: "我自己输入的方案" });
    await app.waitUntil(() => !textIncludes(app, "你喜欢哪种方案？"));
  });
});
