import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, waitText } from "../support/forgeMock";

const PROJECT = {
  id: "proj-1",
  name: "Forge",
  root: "/tmp/forge-project",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

const OTHER = {
  id: "proj-2",
  name: "Other",
  root: "/tmp/other",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

const RUN_A = {
  id: "run-a",
  threadId: "thread-a",
  projectId: "proj-1",
  project: "Forge",
  request: "修复 Forge 的问题",
  status: "completed",
  strategy: "focused",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_300,
};

const RUN_B = {
  id: "run-b",
  threadId: "thread-b",
  projectId: "proj-2",
  project: "Other",
  request: "处理 Other 的任务",
  status: "completed",
  strategy: "focused",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_400,
};

function detailFor(run: typeof RUN_A) {
  return {
    run: {
      id: run.id,
      projectId: run.projectId,
      request: run.request,
      status: run.status,
      strategy: run.strategy,
      createdAt: run.createdAt,
      updatedAt: run.updatedAt,
      threadId: run.threadId,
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
    transcript: "历史回答 " + run.id,
    segments: [],
    threadId: run.threadId,
    usage: null,
    contextUsage: null,
    model: "magpie / flash",
    skills: [],
  };
}

function createMock() {
  return createForgeMock({
    bootstrap: { projects: [PROJECT, OTHER], runs: [RUN_A, RUN_B], settings: { projectId: PROJECT.id } },
    routes: {
      "/events": (body) => detailFor(body.run_id === RUN_B.id ? RUN_B : RUN_A),
    },
  });
}

describe("Sidebar project groups", () => {
  test("SG-1 current project group starts expanded and other groups collapse and expand on press", async () => {
    const mock = createMock();
    const app = await openForge(mock);
    await app.waitFor("id:task-group-proj-1");
    await app.waitFor("id:task-open-thread-a");
    expect(app.shows("id:task-group-proj-2")).toBe(true);
    expect(app.shows("id:task-open-thread-b")).toBe(false);

    await app.press("id:task-group-proj-2");
    await app.waitFor("id:task-open-thread-b");
    await app.press("id:task-group-proj-2");
    await app.waitUntil(() => !app.shows("id:task-open-thread-b"));
  });

  test("SG-2 searching expands matching groups and filters by project name", async () => {
    const mock = createMock();
    const app = await openForge(mock);
    await app.waitFor("id:task-open-thread-a");
    await app.type("id:task-search", "Other");
    await app.waitFor("id:task-open-thread-b");
    expect(app.shows("id:task-open-thread-a")).toBe(false);
    expect(app.shows("id:task-group-proj-1")).toBe(false);
  });
});

describe("Fixed project in existing conversations", () => {
  test("SG-3 new task can pick a project; opening a conversation replaces the switcher with a static chip", async () => {
    const mock = createMock();
    const app = await openForge(mock);
    await app.waitFor("id:composer-project-trigger");
    expect(app.shows("id:composer-project-fixed")).toBe(false);

    await app.press("id:task-open-thread-a");
    await waitText(app, "历史回答 run-a");
    expect(app.shows("id:composer-project-trigger")).toBe(false);
    await app.waitFor("id:composer-project-fixed");
    await app.press("id:new-task");
    await app.waitFor("id:composer-project-trigger");
    expect(app.shows("id:composer-project-fixed")).toBe(false);
  });
});
