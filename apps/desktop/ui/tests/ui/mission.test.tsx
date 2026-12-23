import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

const PROJECT = {
  id: "proj-1",
  name: "Forge",
  root: "/tmp/forge-project",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

function summary(overrides: Record<string, unknown> = {}) {
  return {
    id: "m1",
    projectId: "proj-1",
    title: "给退款服务加对账",
    objective: "给退款服务加对账并补测试",
    pipeline: "standard",
    autonomy: 1,
    status: "draft",
    pauseReason: null,
    priority: 0,
    createdAt: 1_700_000_000_000,
    updatedAt: 1_700_000_000_000,
    finishedAt: null,
    ...overrides,
  };
}

function detail(status = "draft", overrides: Record<string, unknown> = {}) {
  return {
    id: "m1",
    projectId: "proj-1",
    parentId: null,
    forkSeq: null,
    title: "给退款服务加对账",
    objective: "给退款服务加对账并补测试",
    pipeline: "standard",
    autonomy: 1,
    status,
    pauseReason: null,
    priority: 0,
    policy: {},
    budget: {},
    playbookId: null,
    triggerId: null,
    stages: [
      { id: "standard:plan", kind: "plan", seq: 0, status: status === "draft" ? "pending" : "running", iteration: 0, checkpoint: null },
      { id: "standard:implement", kind: "implement", seq: 1, status: "pending", iteration: 0, checkpoint: null },
      { id: "standard:verify", kind: "verify", seq: 2, status: "pending", iteration: 0, checkpoint: null },
      { id: "standard:deliver", kind: "deliver", seq: 3, status: "pending", iteration: 0, checkpoint: null },
    ],
    tasks: [],
    attempts: [],
    gates: [],
    inbox: [],
    createdAt: 1_700_000_000_000,
    updatedAt: 1_700_000_000_000,
    finishedAt: null,
    lastSeq: 1,
    eventCount: 1,
    blockingInbox: 0,
    activeStageId: null,
    ...overrides,
  };
}

describe("Mission Control", () => {
  test("lists team tasks, opens detail and starts a draft mission", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary()], settings: { projectId: "proj-1" } },
      routes: {
        "/mission/list": { missions: [summary()] },
        "/mission/detail": () => ({ mission: detail("draft") }),
        "/mission/start": () => ({ mission: detail("running") }),
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-team");
    await waitText(app, "给退款服务加对账");
    expect(textIncludes(app, "还没有团队任务")).toBe(false);

    await app.press("id:mission-open-m1");
    await waitText(app, "给退款服务加对账并补测试");
    expect(textIncludes(app, "plan")).toBe(true);
    expect(app.shows("id:mission-start")).toBe(true);

    await app.press("id:mission-start");
    await app.waitUntil(() => mock.count("/mission/start") >= 1);
    expect(mock.last("/mission/start")!.body).toEqual({ id: "m1" });
    await waitText(app, "执行中");
    expect(app.shows("id:mission-pause")).toBe(true);
    expect(app.shows("id:mission-start")).toBe(false);
  });

  test("creates a mission from the empty team page and posts the objective", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [], settings: { projectId: "proj-1" } },
      routes: {
        "/mission/list": { missions: [] },
        "/mission/create": () => ({
          mission: detail("draft", { id: "m2", title: "给首页加个按钮", objective: "给首页加个按钮" }),
        }),
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-team");
    await waitText(app, "还没有团队任务");
    await app.press("id:mission-new");
    await waitText(app, "新建团队任务");
    await app.type("id:mission-objective", "给首页加个按钮");
    await app.press("id:mission-pipeline-quick");
    await app.press("id:mission-create");
    await app.waitUntil(() => mock.count("/mission/create") >= 1);
    const body = mock.last("/mission/create")!.body;
    expect(body.projectId).toBe("proj-1");
    expect(body.objective).toBe("给首页加个按钮");
    expect(body.pipeline).toBe("quick");
    expect(body.autonomy).toBe(1);
    await waitText(app, "给首页加个按钮");
    expect(app.shows("id:mission-start")).toBe(true);
  });
});
