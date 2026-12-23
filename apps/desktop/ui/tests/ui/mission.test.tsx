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
    tasks: [
      {
        id: "T1",
        planVersion: 1,
        status: status === "draft" ? "ready" : "running",
        risk: "low",
        verifyLevel: 2,
        attempts: status === "draft" ? 0 : 1,
        branch: null,
        est: {},
        card: {
          id: "T1",
          objective: "补齐退款对账",
          kind: "feature",
          acIds: [],
          dependsOn: [],
          readScope: [],
          writeScope: ["src/refund/**"],
          contracts: {},
          risk: "low",
          verifyLevel: 2,
          profile: "worker",
          est: {},
        },
      },
    ],
    attempts:
      status === "draft"
        ? []
        : [
            {
              id: "T1-a1",
              taskId: "T1",
              stageId: "standard:plan",
              role: "worker",
              profile: "worker",
              model: null,
              variant: null,
              status: "queued",
              runId: null,
              tokens: 0,
              cost: 0,
              reservedTokens: 1000,
              reservedCostUsd: 0.1,
              changedFiles: [],
              summary: "",
              reason: null,
            },
          ],
    budgetLedger: {
      reservedTokens: status === "draft" ? 0 : 1000,
      spentTokens: 0,
      reservedCostUsd: status === "draft" ? 0 : 0.1,
      spentCostUsd: 0,
      maxTokens: 100000,
      maxCostUsd: null,
    },
    gates: [],
    inbox: [],
    createdAt: 1_700_000_000_000,
    updatedAt: 1_700_000_000_000,
    finishedAt: null,
    lastSeq: 1,
    eventCount: 1,
    blockingInbox: 0,
    planVersion: 1,
    blackboard: [
      {
        id: "bb-1",
        kind: "contract",
        key: "RefundService.create",
        version: 1,
        status: "active",
        value: { returns: { type: "Refund" } },
        author: "arch",
        evidence: [],
        ts: 1_700_000_000_000,
        supersededBy: null,
      },
    ],
    planProposals: [
      {
        id: "pc-1",
        proposal: { kind: "change_scope", target: "T1", reason: "缩小范围", tasks: [], supersede: [], scope: ["src/refund/**"], dependsOn: null },
        status: "applied",
        createdAt: 1_700_000_000_000,
        feedback: null,
      },
    ],
    triage: [
      {
        id: "triage-1",
        taskId: "T1",
        attemptId: "T1-a1",
        category: "policy",
        confidence: 0.9,
        action: "reject",
        signature: "out of write scope",
        repro: null,
        createdAt: 1_700_000_000_000,
      },
    ],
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
    expect(textIncludes(app, "计划")).toBe(true);
    expect(textIncludes(app, "补齐退款对账")).toBe(true);
    expect(textIncludes(app, "src/refund/**")).toBe(true);
    expect(app.shows("id:mission-start")).toBe(true);

    await app.press("id:mission-start");
    await app.waitUntil(() => mock.count("/mission/start") >= 1);
    expect(mock.last("/mission/start")!.body).toEqual({ id: "m1" });
    await waitText(app, "执行中");
    expect(app.shows("id:mission-pause")).toBe(true);
    expect(app.shows("id:mission-start")).toBe(false);
    expect(textIncludes(app, "T1-a1")).toBe(true);
    expect(textIncludes(app, "RefundService.create")).toBe(true);
    expect(textIncludes(app, "pc-1")).toBe(true);
    expect(textIncludes(app, "policy")).toBe(true);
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
    await app.type("id:mission-composer-input", "给首页加个按钮");
    await app.press("id:mission-pipeline-quick");
    await app.press("id:mission-send-button");
    await app.waitUntil(() => mock.count("/mission/create") >= 1);
    const body = mock.last("/mission/create")!.body;
    expect(body.projectId).toBe("proj-1");
    expect(body.objective).toBe("给首页加个按钮");
    expect(body.pipeline).toBe("quick");
    expect(body.autonomy).toBe(1);
    await waitText(app, "给首页加个按钮");
    expect(app.shows("id:mission-start")).toBe(true);
  });

  test("answers an open inbox gate from the mission detail", async () => {
    const pending = detail("running", {
      gates: [
        {
          id: "standard:plan:g3",
          stageId: "standard:plan",
          seq: 3,
          kind: "human",
          name: "plan_approval",
          status: "waiting_human",
          attempt: 0,
          result: null,
          decidedBy: null,
        },
      ],
      inbox: [
        {
          id: "inbox-1",
          kind: "approval",
          blocking: true,
          payload: { gateId: "standard:plan:g3", name: "plan_approval" },
          status: "open",
          answer: null,
          createdAt: 1_700_000_000_000,
          answeredAt: null,
        },
      ],
    });
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary({ status: "running" })], settings: { projectId: "proj-1" } },
      routes: {
        "/mission/list": { missions: [summary({ status: "running" })] },
        "/mission/detail": () => ({ mission: pending }),
        "/mission/inbox/answer": () => ({ mission: detail("running", { inbox: [] }) }),
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-team");
    await waitText(app, "给退款服务加对账");
    await app.press("id:mission-open-m1");
    await waitText(app, "计划审批");
    expect(app.shows("id:inbox-pass-inbox-1")).toBe(true);
    await app.press("id:inbox-pass-inbox-1");
    await app.waitUntil(() => mock.count("/mission/inbox/answer") >= 1);
    expect(mock.last("/mission/inbox/answer")!.body).toEqual({ id: "m1", inboxId: "inbox-1", decision: "pass" });
  });


  test("forks a mission and adopts the fork back into the parent", async () => {
    const child = { ...detail("running"), id: "m1-fork", parentId: "m1", forkSeq: 1, forkVariant: "plan_override", title: "给退款服务加对账" };
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary({})], settings: { projectId: "proj-1" } },
      routes: {
        "/mission/list": { missions: [summary({})] },
        "/mission/detail": { mission: detail("running") },
        "/mission/fork": () => ({ mission: child }),
        "/mission/fork/adopt": () => ({ mission: { ...detail("running"), planVersion: 1 } }),
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-team");
    await waitText(app, "给退款服务加对账");
    await app.press("id:mission-open-m1");
    await waitText(app, "概览");
    await app.press("id:mission-fork");
    await waitText(app, "分叉变体：plan_override");
    expect(app.shows("id:mission-adopt-fork")).toBe(true);
    await app.press("id:mission-adopt-fork");
    await app.waitUntil(() => mock.count("/mission/fork/adopt") >= 1);
    expect(mock.last("/mission/fork/adopt")!.body).toEqual({ id: "m1-fork" });
  });
  test("mission control tabs, steer/takeover/handback and rollback", async () => {
    let attemptStatus = "running";
    const fixture = () =>
      detail("running", {
        stages: [
          { id: "standard:plan", kind: "plan", seq: 0, status: "passed", iteration: 0, checkpoint: null },
          { id: "standard:implement", kind: "implement", seq: 1, status: "passed", iteration: 0, checkpoint: null },
          { id: "standard:verify", kind: "verify", seq: 2, status: "pending", iteration: 0, checkpoint: null },
          { id: "standard:deliver", kind: "deliver", seq: 3, status: "pending", iteration: 0, checkpoint: null },
        ],
        attempts: [
          {
            id: "T1-a1",
            taskId: "T1",
            stageId: "standard:implement",
            role: "worker",
            profile: "worker",
            model: null,
            variant: null,
            status: attemptStatus,
            runId: null,
            tokens: 0,
            cost: 0,
            reservedTokens: 1000,
            reservedCostUsd: 0.1,
            changedFiles: [],
            summary: "",
            reason: null,
            steered: [],
            takeoverSummary: null,
          },
        ],
      });
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary({ status: "running" })], settings: { projectId: "proj-1" } },
      routes: {
        "/mission/list": { missions: [summary({ status: "running" })] },
        "/mission/detail": () => ({ mission: fixture() }),
        "/mission/events": {
          events: [{ seq: 1, ts: 1_700_000_000_000, actor: "user", type: "mission.created", payload: { objective: "x" } }],
        },
        "/mission/attempt/steer": () => ({ mission: fixture() }),
        "/mission/attempt/takeover": () => {
          attemptStatus = "takeover";
          return { mission: fixture() };
        },
        "/mission/attempt/handback": () => {
          attemptStatus = "running";
          return { mission: fixture() };
        },
        "/mission/rollback": () => ({ mission: fixture() }),
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-team");
    await waitText(app, "给退款服务加对账");
    await app.press("id:mission-open-m1");
    await waitText(app, "执行尝试（1）");

    await app.press("id:mission-tab-graph");
    await waitText(app, "无依赖（可并行）");
    await app.press("id:mission-tab-timeline");
    await waitText(app, "mission.created");
    await app.press("id:mission-tab-overview");
    await app.type("id:steer-input-T1-a1", "先写测试");
    await app.press("id:steer-send-T1-a1");
    await app.waitUntil(() => mock.count("/mission/attempt/steer") >= 1);
    expect(mock.last("/mission/attempt/steer")!.body).toEqual({ id: "m1", attemptId: "T1-a1", message: "先写测试" });
    await app.press("id:takeover-T1-a1");
    await app.waitUntil(() => mock.count("/mission/attempt/takeover") >= 1);
    await waitText(app, "交还");
    await app.press("id:handback-T1-a1");
    await app.waitUntil(() => mock.count("/mission/attempt/handback") >= 1);
    await app.press("id:mission-rollback-standard:implement");
    await app.waitUntil(() => mock.count("/mission/rollback") >= 1);
    expect(mock.last("/mission/rollback")!.body.targetStageId).toBe("standard:implement");
  });

  test("keeps a cancelled mission continuable with resume and follow-up message", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [], settings: { projectId: "proj-1" } },
      routes: {
        "/mission/list": { missions: [summary({ status: "cancelled" })] },
        "/mission/detail": () => ({ mission: detail("cancelled") }),
        "/mission/resume": () => ({ mission: detail("running") }),
        "/mission/message": () => ({ mission: detail("running", { messages: [{ role: "user", text: "继续并优先写最小实现", ts: 1 }] }) }),
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-team");
    await waitText(app, "给退款服务加对账");
    await app.press("id:mission-open-m1");
    await waitText(app, "已取消");
    expect(app.shows("id:mission-resume")).toBe(true);
    await app.type("id:mission-msg-composer-input", "继续并优先写最小实现");
    await app.press("id:mission-msg-send-button");
    await app.waitUntil(() => mock.count("/mission/message") >= 1);
    const body = mock.last("/mission/message")!.body;
    expect(body.id).toBe("m1");
    expect(body.text).toBe("继续并优先写最小实现");
    expect(body.model).toBeTruthy();
    expect(body.thinkingLevel).toBeTruthy();
  });
});
