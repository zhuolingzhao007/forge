import type { MissionDetail, MissionSummary } from "../../src/types";
import { describe, expect, test } from "nsh/test";
import { createStateFixture } from "../support/stateFixture";
import { createMission } from "../../src/state/mission";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

const PROJECT = {
  id: "proj-1",
  name: "Forge",
  root: "/tmp/forge-project",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

function summary(overrides: Partial<MissionSummary> = {}): MissionSummary {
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

function detail(status = "draft", overrides: Partial<MissionDetail> = {}): MissionDetail {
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
  test("a completed task drains trace pages and retries missing events independently", async () => {
    const { core } = createStateFixture();
    let eventReads = 0;
    const mock = createForgeMock({ routes: {
      "/mission/detail": { mission: detail("completed", { lastSeq: 42 }) },
      "/mission/events": () => {
        if (++eventReads === 1) throw new Error("busy");
        return { events: [{ seq: 42, ts: 42, actor: "system", type: "completed", payload: {} }] };
      },
      "/mission/trace": ({ since, limit = 100 }) => {
        const count = Math.min(limit, 1001 - since);
        return { trace: Array.from({ length: count }, (_, i) => ({
          id: since + i + 1, attemptId: "T1-a1", ts: i, kind: "text", text: "step",
        })) };
      },
    } });
    core.commands.projects.set([PROJECT]);
    const state = createMission(core, { selectProject: core.setProject, refreshRunLists: async () => {} }, mock.api);
    await state.openMission("m1");
    await state.refreshActiveMission();
    await state.refreshActiveMission();
    expect(core.missionTrace().at(-1)?.id).toBe(1001);
    expect(core.missionEvents().map((event) => event.seq)).toEqual([42]);
    expect(eventReads).toBe(2);
  });

  test("late detail and pause results cannot select a different mission", async () => {
    let finishDetail!: () => void;
    let finishPause!: () => void;
    const delayedDetail = new Promise<void>((resolve) => { finishDetail = resolve; });
    const delayedPause = new Promise<void>((resolve) => { finishPause = resolve; });
    // NSH waits for native mocks to settle after a press. Drive the same store directly to overlap requests.
    const { core } = createStateFixture();
    let pausedId: string | undefined;
    const mock = createForgeMock({ routes: {
      "/mission/detail": async ({ id }) => {
        if (id === "m1") await delayedDetail;
        return { mission: detail(id === "m1" ? "draft" : "running", { id }) };
      },
      "/mission/pause": async ({ id }) => {
        pausedId = id;
        await delayedPause;
        return { mission: detail("paused", { id, lastSeq: 2 }) };
      },
    } });
    core.commands.projects.set([PROJECT]);
    const state = createMission(core, { selectProject: core.setProject, refreshRunLists: async () => {} }, mock.api);
    const first = state.openMission("m1");
    await state.openMission("m2");
    finishDetail();
    await first;
    expect(core.missionDetail()?.id).toBe("m2");
    const pause = state.pauseMission();
    expect(pausedId).toBe("m2");
    const reopen = state.openMission("m1");
    expect(core.missionDetail()).toBeNull();
    await reopen;
    finishPause();
    await pause;
    expect(core.selectedMissionId()).toBe("m1");
    expect(core.missionDetail()?.status).toBe("draft");
    const opening = state.openMission("m2");
    state.resetMission();
    await opening;
    expect(core.selectedMissionId()).toBeNull();
    expect(core.missionDetail()).toBeNull();
  });

  test("opening another project's Mission follows its workspace and preserves the selected detail", async () => {
    const other = { id: "other", name: "Other", root: "/tmp/other" };
    const mock = createForgeMock({
      bootstrap: { projects: [other, PROJECT], settings: { projectId: other.id } },
      routes: {
        "/mission/list": { missions: [summary()] },
        "/mission/detail": { mission: detail() },
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:task-group-proj-1");
    await app.press("id:task-group-proj-1");
    await app.waitFor("id:mission-nav-m1");
    expect(mock.last("/project/prepare")?.body.projectId).toBe(other.id);
    await app.press("id:mission-nav-m1");
    await app.waitFor("id:mission-start");
    expect(mock.last("/project/prepare")?.body).toEqual({ projectId: PROJECT.id, action: "start" });
    expect(mock.last("/settings")?.body.projectId).toBe(PROJECT.id);
    expect(mock.last("/mission/events")?.body.id).toBe("m1");
    expect(app.shows("id:composer-project-trigger")).toBe(false);
    await app.waitFor("id:composer-project-fixed");
  });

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
    await app.press("id:runs-open-all");
    await waitText(app, "给退款服务加对账");
    expect(textIncludes(app, "还没有团队任务")).toBe(false);
    expect(app.shows("id:nav-team")).toBe(true);
    await app.press("id:runs-mission-m1");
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

    // Low-frequency controls live in the diagnostics drawer instead of cluttering the main page.
    await app.press("id:mission-diagnostics");
    await app.waitUntil(() => textIncludes(app, "团队共享约定"));
    expect(textIncludes(app, "RefundService.create")).toBe(true);
  });

  test("a forced team runs in the same thread, can be steered and hands follow-ups back to chat", async () => {
    const link = { id: "m2", threadId: "thread-1", runId: "r1", title: "给首页加个按钮", objective: "给首页加个按钮" };
    let completed = false;
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { projectId: "proj-1" } },
      routes: {
        "/run": ({ threadId }) => ({ runId: threadId ? "r2" : "r1", threadId: link.threadId, sessionId: "session-1" }),
        "/live": () => ({ runs: { r1: {
          revision: completed ? 3 : 1, running: !completed, missionId: link.id, status: completed ? "completed" : "executing",
          text: "", segments: [], tools: [], error: null, usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0, costUsd: 0 },
          model: "auto", sessionId: "session-1", threadId: link.threadId, startedAt: 1, finishedAt: null, elapsedMs: 1,
          pendingApproval: null, pendingQuestion: null, pendingPlan: null,
        } } }),
        "/mission/detail": () => ({ mission: detail(completed ? "completed" : "running", { ...link, lastSeq: completed ? 4 : 1 }) }),
        "/mission/message": () => ({ mission: detail("running", { ...link, lastSeq: 2 }) }),
        "/events": { run: {
          id: "r1", projectId: PROJECT.id, request: link.objective, status: "completed", strategy: "parallel", createdAt: 1,
          updatedAt: 2, threadId: link.threadId, missionId: link.id, transcriptError: null, model: "auto",
        }, events: [], report: null, toolCalls: [], files: [], verification: [], plan: null, attachments: [], transcript: "已添加按钮",
          segments: [], threadId: link.threadId, usage: null, contextUsage: null, model: "auto", skills: [] },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:execution-team");
    await app.type("id:composer-input", link.objective);
    await app.press("id:send-button");
    await app.waitFor("id:mission-pause");
    const body = mock.last("/run")!.body;
    expect(body.projectId).toBe(PROJECT.id);
    expect(body.prompt).toBe(link.objective);
    expect(body.executionMode).toBe("team");
    expect(body.pipeline).toBe("quick");
    expect(body.confirmMode).toBe("key");
    expect(mock.count("/mission/create")).toBe(0);
    await waitText(app, link.objective);
    await waitText(app, "执行中");
    expect(app.shows("id:mission-start")).toBe(false);
    expect(app.shows("id:team-activity-r1")).toBe(true);
    expect(app.shows("id:mission-nav-m2")).toBe(false);
    await app.type("id:composer-input", "放在左边");
    await app.press("id:steer-team");
    await app.waitUntil(() => mock.count("/mission/message") === 1);
    expect(mock.last("/mission/message")!.body.id).toBe(link.id);
    expect(mock.last("/mission/message")!.body.text).toBe("放在左边");
    completed = true;
    await waitText(app, "已添加按钮");
    await app.waitFor("id:execution-auto");
    await app.type("id:composer-input", "为什么这么改？");
    await app.press("id:send-button");
    await app.waitUntil(() => mock.count("/run") === 2);
    expect(mock.last("/run")!.body.executionMode).toBe("auto");
    expect(mock.last("/run")!.body.threadId).toBe(link.threadId);
    expect(mock.count("/mission/message")).toBe(1);
  });

  test("an interrupted turn with a surviving team queues the next reply until that team finishes", async () => {
    const link = { id: "team-restored", threadId: "task", runId: "old" };
    const parent = {
      id: link.runId, threadId: link.threadId, projectId: PROJECT.id, project: PROJECT.name,
      request: "Restore my task", status: "interrupted", strategy: "parallel", createdAt: 1,
    };
    let finished = false;
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], runs: [parent], settings: { projectId: PROJECT.id } },
      routes: {
        "/mission/list": { missions: [summary({ ...link, status: "running" })] },
        "/events": { run: { ...parent, missionId: link.id }, threadId: link.threadId, transcript: "",
          toolCalls: [], attachments: [], events: [], files: [], plan: null, report: null,
          model: "auto", usage: null, verification: [] },
        "/mission/detail": () => ({ mission: detail(finished ? "completed" : "running", {
          ...link, lastSeq: finished ? 2 : 1,
        }) }),
        "/run": { runId: "answer", threadId: link.threadId, sessionId: "s" },
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:task-open-task");
    expect(app.shows("id:mission-nav-team-restored")).toBe(false);
    await app.press("id:task-open-task");
    await app.waitFor("id:mission-pause");
    await app.type("id:composer-input", "Explain the result");
    await app.press("id:followup-button");
    expect(mock.count("/run")).toBe(0);
    finished = true;
    await app.waitUntil(() => mock.count("/run") === 1);
    expect(mock.last("/run")!.body.threadId).toBe(link.threadId);
    expect(mock.last("/run")!.body.prompt).toBe("Explain the result");
    expect(mock.last("/run")!.body.executionMode).toBe("auto");
    expect(mock.count("/mission/message")).toBe(0);
  });

  test("a late delegation response cannot replace another thread's approvals", async () => {
    let release!: () => void;
    const pending = new Promise<void>((resolve) => { release = resolve; });
    const { core, conversation } = createStateFixture();
    const mock = createForgeMock({ routes: {
      "/mission/detail": async ({ id }) => {
        if (id === "first") await pending;
        return { mission: detail("running", { id, runId: id, threadId: "task-" + id }) };
      },
    } });
    const state = createMission(core, { selectProject: core.setProject, refreshRunLists: async () => {} }, mock.api);
    core.setProject(PROJECT);
    conversation.restoreSession({
      runId: "first", thread: "task-first", prompt: "", frame: null,
    });
    const opening = state.openDelegation("first", "first");
    conversation.restoreSession({
      runId: "second", thread: "task-second", prompt: "", frame: null,
    });
    await state.openDelegation("second", "second");
    release();
    await opening;
    expect(core.activeDelegation()?.id).toBe("second");
    expect(mock.count("/mission/events")).toBe(1);
    expect(mock.last("/mission/events")!.body.id).toBe("second");
  });

  test("a failed task reads as needing action and offers retry, skip and stop", async () => {
    const failed = detail("running", {
      attention: "failure",
      inbox: [
        { id: "inbox-triage-1", kind: "triage", blocking: true, payload: { taskId: "T1", reason: "worker produced no file changes" }, status: "open", answer: null, createdAt: 1, answeredAt: null, actions: ["retry", "skip"] },
      ],
    });
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary({ status: "running", attention: "failure" })], settings: { projectId: "proj-1" } },
      routes: {
        "/mission/list": { missions: [summary({ status: "running", attention: "failure" })] },
        "/mission/detail": () => ({ mission: failed }),
        "/mission/inbox/answer": () => ({ mission: detail("running") }),
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:runs-open-all");
    await waitText(app, "需要处理");
    await app.press("id:runs-mission-m1");
    await app.waitFor("id:inbox-retry");
    expect(app.shows("id:inbox-skip")).toBe(true);
    expect(app.shows("id:inbox-stop")).toBe(true);
    expect(textIncludes(app, "worker produced no file changes")).toBe(true);
    expect(textIncludes(app, "批准此项")).toBe(false);

    await app.press("id:inbox-retry");
    await app.waitUntil(() => mock.count("/mission/inbox/answer") >= 1);
    expect(mock.last("/mission/inbox/answer")!.body).toEqual({ id: "m1", inboxId: "inbox-triage-1", decision: "retry" });
    await app.waitUntil(() => !app.shows("id:inbox-retry"));
    await waitText(app, "执行中");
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
    await app.press("id:runs-open-all");
    await waitText(app, "给退款服务加对账");
    await app.press("id:runs-mission-m1");
    await waitText(app, "计划待确认");
    expect(app.shows("id:mission-plan-approve")).toBe(true);
    expect(app.shows("id:mission-msg-composer-input")).toBe(true);
    await app.press("id:mission-plan-approve");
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
    await app.press("id:runs-open-all");
    await waitText(app, "给退款服务加对账");
    await app.press("id:runs-mission-m1");
    await waitText(app, "给退款服务加对账并补测试");
    await app.press("id:mission-diagnostics");
    await app.waitUntil(() => app.shows("id:mission-fork"));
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
    await app.press("id:runs-open-all");
    await waitText(app, "给退款服务加对账");
    await app.press("id:runs-mission-m1");
    await waitText(app, "给退款服务加对账并补测试");
    if (!app.shows("id:steer-input-T1-a1")) await app.press("id:worker-T1");
    await app.waitUntil(() => app.shows("id:steer-input-T1-a1"));
    await app.type("id:steer-input-T1-a1", "先写测试");
    await app.press("id:steer-send-T1-a1");
    await app.waitUntil(() => mock.count("/mission/attempt/steer") >= 1);
    expect(mock.last("/mission/attempt/steer")!.body).toEqual({ id: "m1", attemptId: "T1-a1", message: "先写测试" });
    await app.press("id:takeover-T1-a1");
    await app.waitUntil(() => mock.count("/mission/attempt/takeover") >= 1);
    await waitText(app, "交还");
    await app.press("id:handback-T1-a1");
    await app.waitUntil(() => mock.count("/mission/attempt/handback") >= 1);
    await app.press("id:mission-diagnostics");
    await app.waitUntil(() => app.shows("id:mission-rollback-standard:implement"));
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
    await app.press("id:runs-open-all");
    await waitText(app, "给退款服务加对账");
    await app.press("id:runs-mission-m1");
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

describe("Mission confirmation and follow-up UX", () => {
  test("plan approval stays above composer, reject passes feedback, auto mode releases gates", async () => {
    const pending = detail("running", {
      gates: [
        {
          id: "standard:plan:i0:g3",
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
          id: "inbox-pa",
          kind: "approval",
          blocking: true,
          payload: { gateId: "standard:plan:i0:g3", name: "plan_approval" },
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
        "/mission/confirm-mode": () => ({ mission: detail("running", { inbox: [], policy: { confirmMode: "auto" } }) }),
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:runs-open-all");
    await waitText(app, "给退款服务加对账");
    await app.press("id:runs-mission-m1");
    await waitText(app, "计划待确认");

    // Diagnostics drawer is closed by default (must not overlay or cover buttons).
    expect(textIncludes(app, "详情与诊断")).toBe(false);
    expect(app.shows("id:mission-msg-composer-input")).toBe(true);

    // Clicking "switch to auto" updates confirmation mode via API and releases gates.
    await app.press("id:mission-plan-auto");
    await app.waitUntil(() => mock.count("/mission/confirm-mode") >= 1);
    expect(mock.last("/mission/confirm-mode")!.body).toEqual({ id: "m1", mode: "auto" });
  });

  test("sending feedback while waiting for plan approval posts mission message instead of restarting whole mission", async () => {
    const pending = detail("running", {
      inbox: [
        {
          id: "inbox-pa",
          kind: "approval",
          blocking: true,
          payload: { gateId: "standard:plan:i0:g3", name: "plan_approval" },
          status: "open",
          answer: null,
          createdAt: 1_700_000_000_000,
          answeredAt: null,
        },
      ],
      stages: [
        { id: "standard:plan", kind: "plan", seq: 0, status: "gating", iteration: 0, checkpoint: null },
        { id: "standard:implement", kind: "implement", seq: 1, status: "pending", iteration: 0, checkpoint: null },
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
    await app.press("id:runs-open-all");
    await waitText(app, "给退款服务加对账");
    await app.press("id:runs-mission-m1");
    await waitText(app, "计划待确认");
    // Approval overlay covers the composer and provides its own feedback input.
    expect(app.shows("id:approval-review-panel")).toBe(true);
    await app.type("id:approval-panel-feedback", "不用写 README");
    await app.press("id:mission-plan-reject");
    await app.waitUntil(() => mock.count("/mission/inbox/answer") >= 1);
    expect(mock.last("/mission/inbox/answer")!.body.id).toBe("m1");
    expect(mock.last("/mission/inbox/answer")!.body.decision).toBe("fail");
    expect(mock.last("/mission/inbox/answer")!.body.feedback).toBe("不用写 README");
  });
});

describe("Approval detail review UX", () => {
  test("approval covers composer, details render in right side panel, and panel follows task lifecycle", async () => {
    let currentStatus = "running";
    let inboxOpen = true;
    const detailText = "完整实现要求：" + "这一段是模型的完整任务要求，不能被省略号截断。".repeat(2);
    const makeDetail = () => detail(currentStatus, {
      tasks: [
        {
          id: "T1", planVersion: 1, status: "ready", risk: "low", verifyLevel: 2, attempts: 0, branch: null, est: null,
          card: { id: "T1", objective: detailText, kind: "feature", acIds: [], dependsOn: [], readScope: [], writeScope: ["src/a.ts"], contracts: null, risk: "low", verifyLevel: 2, profile: "worker", est: null },
        },
        {
          id: "T2", planVersion: 1, status: "blocked", risk: "medium", verifyLevel: 3, attempts: 0, branch: null, est: {},
          card: { id: "T2", objective: "第二条任务的完整说明", kind: "feature", acIds: [], dependsOn: ["T1"], readScope: [], writeScope: ["tests/a.test.ts"], contracts: {}, risk: "medium", verifyLevel: 3, profile: "worker", est: {} },
        },
      ],
      inbox: inboxOpen
        ? [{ id: "inbox-side", kind: "approval", blocking: true, payload: { gateId: "standard:plan:i0:g3", name: "plan_approval" }, status: "open", answer: null, createdAt: 1, answeredAt: null }]
        : [],
    });
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary({ status: "running" })], settings: { projectId: "proj-1" } },
      routes: {
        "/mission/list": { missions: [summary({ status: "running" })] },
        "/mission/detail": () => ({ mission: makeDetail() }),
        "/mission/inbox/answer": () => {
          inboxOpen = false;
          return { mission: makeDetail() };
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:runs-open-all");
    await waitText(app, "给退款服务加对账");
    await app.press("id:runs-mission-m1");

    // Bottom approval panel + right side detail panel both open automatically.
    await waitText(app, "计划待确认");
    await app.waitUntil(() => app.shows("id:approval-detail-panel"));
    expect(app.shows("id:approval-review-panel")).toBe(true);
    expect(app.shows("id:mission-msg-composer-input")).toBe(true);

    // Right panel contains full untruncated first task detail
    await waitText(app, detailText);
    expect(textIncludes(app, "src/a.ts")).toBe(true);
    expect(textIncludes(app, "接口与契约约定")).toBe(false);
    expect(textIncludes(app, "验证要求 L2")).toBe(true);
    expect(app.shows("id:approval-verify-level-note")).toBe(true);

    // Click second item in bottom list -> right panel updates
    await app.press("id:approval-select-task-T2");
    await waitText(app, "第二条任务的完整说明");
    expect(textIncludes(app, "需在 T1 完成后执行")).toBe(true);
    expect(textIncludes(app, "tests/a.test.ts")).toBe(true);

    // Approve -> pending inbox clears -> side detail panel automatically closes (does NOT stay open).
    await app.press("id:mission-plan-approve");
    await app.waitUntil(() => !app.shows("id:approval-detail-panel"));
    await app.waitUntil(() => !app.shows("id:approval-review-panel"));
    expect(app.shows("id:approval-detail-panel")).toBe(false);
  });

  test("tool approval shows full command detail in the right side panel", async () => {
    const longCmd = "python3 scripts/migrate.py --env=production --apply && echo done";
    const pending = detail("running", {
      inbox: [
        {
          id: "inbox-tool-1", kind: "tool_approval", blocking: true,
          payload: { tool: "run_command", path: ".", summary: "执行命令 " + longCmd, detail: "$ " + longCmd + "\n工作目录：/tmp/work", attemptId: "T1-a1" },
          status: "open", answer: null, createdAt: 1, answeredAt: null,
        },
      ],
    });
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary({ status: "running" })], settings: { projectId: "proj-1" } },
      routes: {
        "/mission/list": { missions: [summary({ status: "running" })] },
        "/mission/detail": () => ({ mission: pending }),
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:runs-open-all");
    await waitText(app, "给退款服务加对账");
    await app.press("id:runs-mission-m1");
    await waitText(app, "审批详情");
    await app.waitUntil(() => app.shows("id:approval-detail-panel"));
    expect(textIncludes(app, "$ " + longCmd)).toBe(true);
    expect(textIncludes(app, "工作目录：/tmp/work")).toBe(true);
  });
});

describe("Mission deletion", () => {
  test("deletes a non-running mission from sidebar with confirmation dialog and backend call", async () => {
    const list = [
      summary({ id: "done-m1", title: "已完成团队任务", status: "completed" }),
      summary({ id: "done-m2", title: "另一个已完成任务", status: "failed" }),
    ];
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: list, settings: { projectId: "proj-1" } },
      routes: {
        "/mission/list": { missions: list },
        "/mission/delete": { ok: true, deleted: true },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    expect(app.shows("id:nav-team")).toBe(true);
    await app.waitUntil(() => app.shows("id:mission-delete-done-m1"));
    await app.press("id:mission-delete-done-m1");
    await app.waitUntil(() => app.shows("id:delete-confirm"));
    await app.press("id:delete-confirm");
    await app.waitUntil(() => mock.count("/mission/delete") >= 1);
    expect(mock.last("/mission/delete")!.body).toEqual({ id: "done-m1" });
  });

  test("deletes a running mission from sidebar with confirmation dialog and backend call", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary({ id: "m-run", status: "running" })], settings: { projectId: "proj-1" } },
      routes: {
        "/mission/list": { missions: [summary({ id: "m-run", status: "running" })] },
        "/mission/delete": { ok: true, deleted: true },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    expect(app.shows("id:nav-team")).toBe(true);
    await app.waitUntil(() => textIncludes(app, "给退款服务加对账"));
    await app.waitUntil(() => app.shows("id:mission-delete-m-run"));
    await app.press("id:mission-delete-m-run");
    await app.waitUntil(() => app.shows("id:delete-confirm"));
    await app.press("id:delete-confirm");
    await app.waitUntil(() => mock.count("/mission/delete") >= 1);
    expect(mock.last("/mission/delete")!.body).toEqual({ id: "m-run" });
    await app.waitUntil(() => !app.shows("id:mission-delete-m-run"));
  });
});
