import type { LiveRun, PendingQuestion } from "../../src/types";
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

const LIVE_RUN: LiveRun = {
  revision: 7,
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
  pendingQuestion: null,
  pendingPlan: null,
};

async function openPendingQuestion(question: PendingQuestion) {
  let pendingQuestion: PendingQuestion | null = question;
  const mock = createForgeMock({
    bootstrap: { projects: [PROJECT], runs: [RUN_ROW], settings: { projectId: "proj-1" } },
    routes: {
      "/events": RUN_DETAIL,
      "/project/tree": { files: [], truncated: false },
      "/live": () => ({
        runs: {
          "run-1": {
            ...LIVE_RUN,
            pendingQuestion,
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
  test("opening historical chat activates its workspace even before its next turn", async () => {
    const other = { id: "other", name: "Other", root: "/tmp/other" };
    const mock = createForgeMock({
      bootstrap: { projects: [other, PROJECT], runs: [RUN_ROW], settings: { projectId: other.id } },
      routes: { "/events": { ...RUN_DETAIL, run: { ...RUN_DETAIL.run, status: "completed" }, transcript: "历史回答" } },
    });
    const app = await openForge(mock);
    await app.waitFor("id:task-group-proj-1");
    await app.press("id:task-group-proj-1");
    await app.waitFor("id:task-open-thread-1");
    expect(mock.last("/project/prepare")?.body.projectId).toBe(other.id);
    await app.press("id:task-open-thread-1");
    await waitText(app, "历史回答");
    expect(mock.last("/project/prepare")?.body).toEqual({ projectId: PROJECT.id, action: "start" });
    expect(mock.count("/project/prepare")).toBe(2);
  });

  test("shows the answer committed as a task is reopened", async () => {
    let committed = false;
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], runs: [RUN_ROW] },
      routes: {
        "/live": () => {
          committed = true;
          return { runs: { "run-1": { ...LIVE_RUN, running: false, status: "completed" } } };
        },
        "/events": () => committed
          ? { ...RUN_DETAIL, run: { ...RUN_DETAIL.run, status: "completed" }, transcript: "刚保存的回答" }
          : RUN_DETAIL,
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:task-open-thread-1");
    await app.press("id:task-open-thread-1");
    await waitText(app, "刚保存的回答");
  });

  test("polls only active runs, keeps unchanged snapshots and checks missing runs against history", async () => {
    const { app, mock } = await openPendingQuestion({ id: "uq-1", question: "你喜欢哪种方案？", options: ["A", "B"], allowFreeText: true });
    mock.set("/live", { runs: {}, unchanged: { "run-1": 600 } });
    await app.waitUntil(() => mock.last("/live")?.body.since?.["run-1"] === 7);
    expect(mock.last("/live")!.body.runIds).toEqual(["run-1"]);
    expect(mock.count("/events")).toBe(1);
    expect(app.shows("id:question-option-A")).toBe(true);
    mock.set("/events", { ...RUN_DETAIL, run: { ...RUN_DETAIL.run, status: "completed" } });
    mock.set("/live", { runs: {} });
    await app.waitUntil(() => mock.count("/events") === 2);
    await app.waitUntil(() => !app.shows("id:question-option-A"));
  });

  test("handles a failed save independently of the status text", async () => {
    const { app, mock } = await openPendingQuestion({ id: "uq-1", question: "你喜欢哪种方案？", options: ["A", "B"], allowFreeText: true });
    mock.set("/live", {
      runs: { "run-1": { ...LIVE_RUN, running: false, saveFailed: true, status: "failed", error: "disk busy", text: "待保存内容", tools: [] } },
    });
    await app.waitUntil(() => mock.count("/bootstrap") === 2);
    expect(mock.last("/bootstrap")!.body).toEqual({ listsOnly: true });
    await waitText(app, "disk busy");
    await waitText(app, "待保存内容");
    expect(mock.count("/events")).toBe(1);
    await app.press("id:new-task");
    await app.press("id:task-open-thread-1");
    await waitText(app, "待保存内容");
    expect(mock.last("/live")!.body).toEqual({ runIds: ["run-1"] });
    mock.set("/events", { ...RUN_DETAIL, run: { ...RUN_DETAIL.run, status: "completed" }, transcript: "已恢复内容" });
    await app.press("id:task-open-thread-1");
    await waitText(app, "已恢复内容");
    expect(textIncludes(app, "disk busy")).toBe(false);
  });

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

    await app.press("id:task-group-proj-1");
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

describe("Sidebar single-agent task deletion", () => {
  test("delete button asks confirmation without opening the task, then deletes via /task/delete", async () => {
    const completedRow = { ...RUN_ROW, status: "completed" };
    const runList = [completedRow];
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], runs: runList, settings: { projectId: PROJECT.id } },
      routes: {
        "/task/delete": (body) => {
          const idx = runList.findIndex((r) => r.threadId === body.taskId || r.id === body.taskId);
          if (idx >= 0) runList.splice(idx, 1);
          return { ok: true, taskId: body.taskId, deleted: 1 };
        },
        "/events": RUN_DETAIL,
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:task-delete-thread-1");
    const eventsBefore = mock.count("/events");
    await app.press("id:task-delete-thread-1");
    await app.waitUntil(() => app.shows("id:delete-confirm"));
    expect(mock.count("/events")).toBe(eventsBefore);
    await app.press("id:delete-confirm");
    await app.waitUntil(() => mock.count("/task/delete") >= 1);
    expect(mock.last("/task/delete")?.body).toEqual({ taskId: "thread-1" });
    await app.waitUntil(() => !app.shows("id:task-delete-thread-1"));
  });
});
