import type { MissionDetail, MissionSummary } from "../../src/types";
import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText, type ForgeMock } from "../support/forgeMock";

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
    title: "实现 add 模块",
    objective: "实现 add 模块",
    pipeline: "standard",
    autonomy: 1,
    status: "completed",
    pauseReason: null,
    priority: 0,
    createdAt: 1_700_000_000_000,
    updatedAt: 1_700_000_000_000,
    finishedAt: null,
    ...overrides,
  };
}

function detail(overrides: Partial<MissionDetail> = {}): MissionDetail {
  return {
    id: "m1",
    projectId: "proj-1",
    parentId: null,
    forkSeq: null,
    title: "实现 add 模块",
    objective: "实现 add 模块",
    pipeline: "standard",
    autonomy: 1,
    status: "completed",
    pauseReason: null,
    priority: 0,
    policy: { confirmMode: "key" },
    budget: {},
    playbookId: null,
    triggerId: null,
    stages: [
      { id: "standard:plan", kind: "plan", seq: 0, status: "passed", iteration: 0, checkpoint: null },
      { id: "standard:implement", kind: "implement", seq: 1, status: "passed", iteration: 0, checkpoint: null },
      { id: "standard:verify", kind: "verify", seq: 2, status: "passed", iteration: 0, checkpoint: null },
      { id: "standard:deliver", kind: "deliver", seq: 3, status: "passed", iteration: 0, checkpoint: null },
    ],
    tasks: [
      {
        id: "T1",
        planVersion: 1,
        status: "merged",
        risk: "low",
        verifyLevel: 2,
        attempts: 1,
        branch: null,
        est: {},
        card: {
          id: "T1",
          objective: "实现 add(a, b) 函数",
          kind: "feature",
          acIds: [],
          dependsOn: [],
          readScope: [],
          writeScope: ["src/lib.rs"],
          contracts: {},
          risk: "low",
          verifyLevel: 2,
          profile: "worker",
          est: {},
        },
      },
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
        status: "accepted",
        runId: null,
        tokens: 1200,
        cost: 0.01,
        reservedTokens: 0,
        reservedCostUsd: 0,
        changedFiles: ["src/lib.rs"],
        summary: "实现了 add 函数",
        reason: null,
      },
    ],
    budgetLedger: {
      reservedTokens: 0,
      spentTokens: 1200,
      reservedCostUsd: 0,
      spentCostUsd: 0.01,
      maxTokens: 100000,
      maxCostUsd: null,
    },
    gates: [],
    inbox: [],
    createdAt: 1_700_000_000_000,
    updatedAt: 1_700_000_000_000,
    finishedAt: 1_700_000_006_000,
    lastSeq: 5,
    eventCount: 5,
    blockingInbox: 0,
    planVersion: 1,
    blackboard: [],
    planProposals: [],
    triage: [],
    activeStageId: null,
    ...overrides,
  };
}

async function openMissionDetail(mock: ForgeMock) {
  const app = await openForge(mock, { platform: "macos" });
  await waitText(app, "今天想让 Forge 做什么？");
  await app.press("id:runs-open-all");
  await app.press("id:runs-mission-m1");
  return app;
}

describe("Mission verification badge and human review recovery UI", () => {
  test("renders pre-merge verification badge on task card and per-check details when expanded", async () => {
    const v = {
      level: "L2",
      passed: true,
      skipped: false,
      outcome: "passed",
      durationMs: 1820,
      summary: "L2 合并前自动验证通过（2/2 项检查通过，耗时 1820ms）",
      checks: [
        { id: "cargo-check", command: "cargo check", kind: "type-check", outcome: "passed", exitCode: 0, durationMs: 820 },
        { id: "cargo-test", command: "cargo test", kind: "test", outcome: "passed", exitCode: 0, durationMs: 1000 },
      ],
    };
    const detailObj = detail({ attempts: [{ ...detail().attempts[0], verification: v }] });
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary()] },
      routes: {
        "/mission/list": { missions: [summary()] },
        "/mission/detail": { mission: detailObj },
        "/mission/trace": { trace: [] },
        "/mission/events": { events: [] },
      },
    });
    const app = await openMissionDetail(mock);
    await app.waitFor("id:worker-verify-badge-T1");
    expect(textIncludes(app, "L2 验证通过")).toBe(true);
    // Expand the card to inspect check-level commands and durations.
    await app.press("id:worker-T1");
    await app.waitFor("id:worker-verify-check-cargo-test");
    expect(textIncludes(app, "cargo check")).toBe(true);
    expect(textIncludes(app, "cargo test")).toBe(true);
    expect(textIncludes(app, "1.8s")).toBe(true);
  });

  test("shows redteam uncertain Inbox in approval panel and approve click resolves it", async () => {
    const rtGate = { id: "g-rt", stageId: "standard:verify", seq: 2, kind: "review", name: "redteam", status: "waiting_human", attempt: 0, result: {}, decidedBy: null };
    const inboxItem = {
      id: "inbox-rt-1",
      kind: "redteam",
      blocking: true,
      payload: { gateId: "g-rt", uncertain: [{ id: "A1", kind: "security", outcome: "uncertain", message: "外部输入长度上限需业务确认" }] },
      status: "open",
      answer: null,
      createdAt: 1,
      answeredAt: null,
    };
    const base = detail({ status: "running", gates: [rtGate], inbox: [inboxItem], activeStageId: "standard:verify" });
    const resolved = detail({
      status: "completed",
      gates: [{ ...rtGate, status: "passed" }],
      inbox: [{ ...inboxItem, status: "answered", answer: { decision: "pass" } }],
    });
    // Make dynamic detail serve base first and resolved after answer.
    let answered = false;
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary({ status: "running" })] },
      routes: {
        "/mission/list": { missions: [summary({ status: "running" })] },
        "/mission/detail": () => ({ mission: answered ? resolved : base }),
        "/mission/trace": { trace: [] },
        "/mission/events": { events: [] },
        "/mission/inbox/answer": () => {
          answered = true;
          return { mission: resolved };
        },
      },
    });
    const app = await openMissionDetail(mock);
    await app.waitFor("id:inbox-pass-inbox-rt-1");
    expect(textIncludes(app, "红队评审：有 1 项不确定项待判断")).toBe(true);
    expect(textIncludes(app, "外部输入长度上限需业务确认")).toBe(true);
    await app.press("id:inbox-pass-inbox-rt-1");
    await app.waitUntil(() => answered);
    expect(mock.last("/mission/inbox/answer")!.body).toMatchObject({ id: "m1", inboxId: "inbox-rt-1", decision: "pass" });
    await app.waitUntil(() => !app.shows("id:inbox-pass-inbox-rt-1"));
  });

  test("reject redteam uncertain with feedback calls inbox answer fail with feedback", async () => {
    const rtGate = { id: "g-rt2", stageId: "standard:verify", seq: 2, kind: "review", name: "redteam", status: "waiting_human", attempt: 0, result: {}, decidedBy: null };
    const inboxItem = {
      id: "inbox-rt-2",
      kind: "redteam",
      blocking: true,
      payload: { gateId: "g-rt2", uncertain: [{ id: "A1", kind: "boundary", outcome: "uncertain", message: "并发边界行为未确认" }] },
      status: "open",
      answer: null,
      createdAt: 1,
      answeredAt: null,
    };
    let answered = false;
    const base = detail({ status: "running", gates: [rtGate], inbox: [inboxItem], activeStageId: "standard:verify" });
    const failedState = detail({ status: "failed", gates: [{ ...rtGate, status: "failed" }], inbox: [{ ...inboxItem, status: "answered" }] });
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary({ status: "running" })] },
      routes: {
        "/mission/list": { missions: [summary({ status: "running" })] },
        "/mission/detail": () => ({ mission: answered ? failedState : base }),
        "/mission/trace": { trace: [] },
        "/mission/events": { events: [] },
        "/mission/inbox/answer": () => {
          answered = true;
          return { mission: failedState };
        },
      },
    });
    const app = await openMissionDetail(mock);
    await app.waitFor("id:approval-panel-feedback");
    await app.type("id:approval-panel-feedback", "需要限制输入长度");
    await app.press("id:inbox-fail-inbox-rt-2");
    await app.waitUntil(() => answered);
    const body = mock.last("/mission/inbox/answer")!.body;
    expect(body).toMatchObject({ id: "m1", inboxId: "inbox-rt-2", decision: "fail", feedback: "需要限制输入长度" });
  });

  test("paused mission after exhausted verify retries accepts follow-up message in composer to resume", async () => {
    const paused = detail({
      status: "paused",
      pauseReason: "任务 T1 自动验证多次未通过（最后失败：L1 合并前自动验证未通过），已暂停",
      tasks: [{ ...detail().tasks[0], status: "failed" }],
    });
    const resumed = detail({ status: "running" });
    let resumedCalled = false;
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], missions: [summary({ status: "paused" })] },
      routes: {
        "/mission/list": { missions: [summary({ status: paused.status as string })] },
        "/mission/detail": () => ({ mission: resumedCalled ? resumed : paused }),
        "/mission/trace": { trace: [] },
        "/mission/events": { events: [] },
        "/mission/message": (body) => {
          if (body.text) resumedCalled = true;
          return { mission: resumed };
        },
      },
    });
    const app = await openMissionDetail(mock);
    await app.waitFor("id:mission-msg-composer-input");
    expect(textIncludes(app, "自动验证多次未通过")).toBe(true);
    await app.type("id:mission-msg-composer-input", "修正类型不匹配后重试");
    await app.press("id:mission-msg-send-button");
    await app.waitUntil(() => resumedCalled);
    expect(String(mock.last("/mission/message")!.body.text)).toContain("修正类型不匹配后重试");
  });
});
