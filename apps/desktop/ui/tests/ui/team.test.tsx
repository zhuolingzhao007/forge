import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText, type ForgeMock } from "../support/forgeMock";

const PROJECT = {
  id: "proj-1",
  name: "Forge",
  root: "/tmp/forge-project",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

const PLAN = {
  objective: "Ship shared API",
  acceptanceCriteria: [{ id: "ac1", description: "API file exists" }],
  contracts: [{ id: "api", owner: "api", version: "v1", paths: ["src/types.ts"], frozen: false }],
  tasks: [
    {
      id: "api",
      objective: "Build API types",
      kind: "implement",
      dependsOn: [],
      skills: [],
      writeScope: ["src/types.ts"],
      resources: [],
      isolation: "shared",
      acceptanceIds: ["ac1"],
      agent: "nsh-engineer",
    },
  ],
};

describe("Team page plan preview", () => {
  test("shows agents, contracts and per-task verification controls after planning", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { projectId: "proj-1" } },
      routes: {
        "/team/plan": () => ({ runId: "plan-run", plan: PLAN }),
        "/project/tree": { files: [], truncated: false },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-team");
    await waitText(app, "让团队拆分并并行完成任务");
    await app.type("id:team-composer-input", "Ship shared API");
    await app.press("id:team-send-button");
    await waitText(app, "执行计划");
    expect(mock.last("/team/plan")!.body.prompt).toBe("Ship shared API");
    expect(textIncludes(app, "nsh-engineer")).toBe(true);
    expect(textIncludes(app, "api · owner api · src/types.ts")).toBe(true);
    expect(textIncludes(app, "ac1: API file exists")).toBe(true);
    expect(textIncludes(app, "每任务合并前验证（shift-left）")).toBe(true);
    expect(app.shows("id:team-verify-nodes")).toBe(true);
    expect(app.shows("id:team-start")).toBe(true);
  });
});

describe("Team task questions", () => {
  const QUESTION = { id: "uq-1", question: "目标载体选哪个？", options: ["A", "B"], allowFreeText: true };
  const teamState = (pendingQuestion: typeof QUESTION | null) => {
    return {
      runId: "run-1",
      running: true,
      status: "executing",
      objective: "Ship shared API",
      plan: PLAN,
      maxAgents: 2,
      verifyLevel: null,
      model: "",
      startedAt: 1,
      finishedAt: null,
      elapsedMs: 1,
      tasks: [
        {
          taskId: "t1",
          localId: "api",
          objective: "Build API types",
          kind: "implement",
          dependsOn: [],
          writeScope: ["src/types.ts"],
          resources: [],
          status: "running",
          text: "",
          summary: "",
          error: null,
          startedAt: null,
          finishedAt: null,
          durationMs: 0,
          usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0, costUsd: 0 },
          tools: [],
          pendingApprovals: [],
          pendingQuestion,
        },
      ],
      verification: null,
      failures: [],
      error: null,
    };
  };
  const teamRoutes = (live: () => unknown) => ({
    "/team/plan": () => ({ runId: "plan-run", plan: PLAN }),
    "/team/start": () => ({ runId: "run-1", threadId: "run-1", team: teamState(null), request: "Ship shared API" }),
    "/live": () => ({ runs: {}, teams: { "run-1": live() } }),
    "/project/tree": { files: [], truncated: false },
    "/answer": () => ({ ok: true }),
  });
  const startTeam = async (mock: ForgeMock) => {
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-team");
    await waitText(app, "让团队拆分并并行完成任务");
    await app.type("id:team-composer-input", "Ship shared API");
    await app.press("id:team-send-button");
    await waitText(app, "执行计划");
    await app.press("id:team-start");
    return app;
  };

  test("shows the ask_user card on a team task and posts the answer", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { projectId: "proj-1" } },
      routes: teamRoutes(() => teamState(QUESTION)),
    });
    const app = await startTeam(mock);
    await waitText(app, "目标载体选哪个？");
    expect(textIncludes(app, "待回答")).toBe(true);
    await app.press("id:question-option-A");
    await app.waitUntil(() => mock.count("/answer") >= 1);
    expect(mock.last("/answer")!.body).toEqual({ id: "uq-1", answer: "A" });
  });

  test("shows a team question that arrives later via /live polling and clears it after answering", async () => {
    let liveTeam = teamState(null);
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { projectId: "proj-1" } },
      routes: teamRoutes(() => liveTeam),
    });
    mock.set("/answer", () => {
      liveTeam = teamState(null);
      return { ok: true };
    });
    const app = await startTeam(mock);
    await waitText(app, "Build API types");
    expect(textIncludes(app, "目标载体选哪个？")).toBe(false);
    liveTeam = teamState(QUESTION);
    await waitText(app, "目标载体选哪个？");
    expect(textIncludes(app, "待回答")).toBe(true);
    await app.press("id:question-option-A");
    await app.waitUntil(() => mock.count("/answer") >= 1);
    expect(mock.last("/answer")!.body).toEqual({ id: "uq-1", answer: "A" });
    await app.waitUntil(() => !textIncludes(app, "目标载体选哪个？"));
  });

  test("marks the sidebar task needs-input when a background team task asks a question", async () => {
    let liveTeam = teamState(null);
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { projectId: "proj-1" } },
      routes: teamRoutes(() => liveTeam),
    });
    const app = await startTeam(mock);
    await waitText(app, "Build API types");
    await app.press("id:new-task");
    liveTeam = teamState(QUESTION);
    await waitText(app, "待确认");
  });
});
