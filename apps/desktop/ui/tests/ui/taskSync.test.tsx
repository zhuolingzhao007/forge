import { describe, expect, test } from "nsh/test";
import type { LiveQuery, SyncWaitResponse } from "../../src/api/generated";
import { createStateFixture } from "../support/stateFixture";
import { emptyTurn } from "../../src/lib/turns";
import { createLiveRuns } from "../../src/state/live";
import { createMission } from "../../src/state/mission";
import { startTaskSync } from "../../src/state/polling";
import type { LiveRun, LiveSnapshot, MissionDetail } from "../../src/types";
import { createForgeMock, openForge } from "../support/forgeMock";

const version = { epoch: "host-1", runs: 9, mission: 2, trace: 5 };

function frame(revision: number): LiveRun {
  return {
    revision, running: true, status: "running", text: String(revision), tools: [], error: null,
    usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0, costUsd: 0 },
    model: "test", sessionId: "session", threadId: "thread", startedAt: Date.now(),
    finishedAt: null, elapsedMs: 0, pendingApproval: null,
  };
}

function missionFrame(seq: number): MissionDetail {
  return {
    id: "m1", projectId: "p", parentId: null, forkSeq: null, title: "task", objective: "goal",
    pipeline: "quick", autonomy: 1, status: seq === 1 ? "running" : "completed",
    pauseReason: null, priority: 0, policy: {}, budget: {}, playbookId: null, triggerId: null,
    gates: [], inbox: [], tasks: [], stages: [], attempts: [], createdAt: 1, updatedAt: 1,
    finishedAt: null, lastSeq: seq, eventCount: seq,
  };
}

describe("Incremental task sync", () => {
  test("an idle app sends no wait, live or mission requests after bootstrap", async () => {
    const mock = createForgeMock();
    const app = await openForge(mock);
    await app.wait(310);
    expect(mock.count("/sync/wait")).toBe(0);
    expect(mock.count("/live")).toBe(0);
    expect(mock.count("/mission/detail")).toBe(0);
  });

  test("a restart drops old run revisions and a broken wait falls back to incremental reads", async () => {
    const waits: string[] = [];
    const reads: LiveQuery[] = [];
    const mock = createForgeMock({
      bootstrap: { live: { a: frame(9) } },
      routes: {
        "/sync/wait": ({ since }) => {
          waits.push(since?.epoch || "initial");
          if (waits.length === 2) throw new Error("bridge closed");
          return { version: since ? { ...version, epoch: "host-2", runs: 1 } : version, timedOut: false };
        },
        "/live": (query): LiveSnapshot => {
          reads.push(query);
          return query.since?.a === 9 ? { runs: {}, unchanged: { a: 100 } } : { runs: { a: frame(1) } };
        },
      },
    });
    const app = await openForge(mock);
    await app.waitUntil(() => reads.length >= 3);
    expect(waits.slice(0, 3)).toEqual(["initial", "host-1", "host-1"]);
    expect(reads.slice(0, 3).map((read) => read.since)).toEqual([{ a: 9 }, { a: 9 }, {}]);
  });

  test("a late wait cannot refresh the replacement selection", async () => {
    let release!: (response: SyncWaitResponse) => void;
    const response = new Promise<SyncWaitResponse>((resolve) => { release = resolve; });
    const calls: string[] = [];
    const stop = startTaskSync({
      runs: true,
      mission: true,
      wait: () => response,
      pollRuns: async () => { calls.push("runs"); },
      pollMission: async () => { calls.push("mission"); },
    });
    stop?.();
    release({ version, timedOut: false });
    await response;
    expect(calls).toEqual([]);
  });

  test("out-of-order live responses and old views cannot replace the newest frame", async () => {
    const { core, conversation } = createStateFixture();
    conversation.beginTurn(emptyTurn("turn-a", "prompt"));
    conversation.acceptTurn("turn-a", "a", "thread");
    core.setActiveRuns(["a"]);
    let view = 1;
    const finished: string[] = [];
    const pending: ((snapshot: LiveSnapshot) => void)[] = [];
    const mock = createForgeMock({ routes: {
      "/live": () => new Promise<LiveSnapshot>((resolve) => pending.push(resolve)),
    } });
    const { pollLive } = createLiveRuns(core, {
      ...conversation,
      viewVersion: () => view,
      finishRun: async (id) => { finished.push(id); },
      finishSaveFailure: async (id) => { finished.push(id); },
    }, { selectInspectorTab() {} }, mock.api);
    const first = pollLive("host-1");
    const second = pollLive("host-1");
    pending[1]({ runs: { a: frame(9) } });
    await second;
    pending[0]({ runs: {} });
    await first;
    const stale = pollLive();
    view += 2;
    pending[2]({ runs: { a: { ...frame(10), running: false } } });
    await stale;
    expect(core.live()?.revision).toBe(9);
    expect(finished).toEqual([]);
    const restarted = pollLive("host-2");
    pending[3]({ runs: { a: frame(1) } });
    await restarted;
    expect(core.live()?.revision).toBe(1);
  });

  test("a new selection detects a restart and retries a failed live baseline without old revisions", async () => {
    const { core, conversation } = createStateFixture();
    conversation.beginTurn(emptyTurn("turn-a", "prompt"));
    conversation.acceptTurn("turn-a", "a", "thread");
    core.setActiveRuns(["a"]);
    const reads: LiveQuery[] = [];
    const mock = createForgeMock({ routes: {
      "/live": (query) => {
        reads.push(query);
        if (reads.length === 2) throw new Error("lost read after wake");
        return { runs: { a: frame(reads.length === 1 ? 9 : 1), b: frame(1) } };
      },
    } });
    const { pollLive } = createLiveRuns(core, {
      ...conversation,
      viewVersion: () => 1,
      finishRun: async () => {},
      finishSaveFailure: async () => {},
    }, { selectInspectorTab() {} }, mock.api);
    await pollLive("host-1");
    core.setActiveRuns(["a", "b"]);
    await pollLive("host-2");
    expect(core.live()?.revision).toBe(9);
    await pollLive();
    expect(core.live()?.revision).toBe(1);
    await pollLive("host-2");
    expect(reads.map((read) => read.since)).toEqual([{}, {}, {}, { a: 1, b: 1 }]);
  });

  test("expired approvals, plans and answers refresh without claiming success or clearing pending input", async () => {
    const { core, conversation } = createStateFixture();
    conversation.beginTurn(emptyTurn("turn-a", "prompt"));
    conversation.acceptTurn("turn-a", "a", "thread");
    core.setActiveRuns(["a"]);
    const mock = createForgeMock({ routes: {
      "/approve": { ok: false, allow: true, remember: true },
      "/plan/decide": { ok: false, approved: true },
      "/answer": { ok: false },
      "/live": { runs: {}, unchanged: { a: 10 } },
    } });
    const actions = createLiveRuns(core, {
      ...conversation,
      viewVersion: () => 1,
      finishRun: async () => {},
      finishSaveFailure: async () => {},
    }, { selectInspectorTab() {} }, mock.api);
    conversation.publishLive({ ...frame(1), pendingApproval: { id: "ap", tool: "edit", path: "a", summary: "edit a" } });
    await actions.approve("ap", true, true);
    expect(core.notice()).toBe("审批请求已过期，正在刷新对话");
    expect(core.live()?.pendingApproval?.id).toBe("ap");
    conversation.publishLive({ ...frame(2), pendingPlan: { id: "pl", plan: {} } });
    await actions.decidePlan("pl", true, "");
    expect(core.notice()).toBe("计划审批已过期，正在刷新对话");
    expect(core.live()?.pendingPlan?.id).toBe("pl");
    const question = { id: "q", question: "Choose", options: ["A"], allowFreeText: true };
    conversation.publishLive({ ...frame(3), pendingQuestion: question });
    mock.set("/live", { runs: { a: { ...frame(4), pendingQuestion: { ...question, id: "new" } } } });
    await actions.answerQuestion("q", "A");
    expect(core.notice()).toBe("问题已过期，正在刷新对话");
    expect(core.live()?.pendingQuestion?.id).toBe("new");
    expect(mock.count("/live")).toBe(3);
    core.setNotice("");
  });

  test("late approval results cannot affect a reopened view of the same run", async () => {
    const { core, conversation } = createStateFixture();
    conversation.beginTurn(emptyTurn("turn-a", "prompt"));
    conversation.acceptTurn("turn-a", "a", "thread");
    core.setActiveRuns(["a"]);
    conversation.publishLive({ ...frame(1), pendingApproval: { id: "ap", tool: "edit", path: "a", summary: "edit a" } });
    let view = 1;
    const mock = createForgeMock({ routes: { "/approve": { ok: false, allow: true, remember: true } } });
    const actions = createLiveRuns(core, {
      ...conversation,
      viewVersion: () => view,
      finishRun: async () => {},
      finishSaveFailure: async () => {},
    }, { selectInspectorTab() {} }, mock.api);
    const expired = actions.approve("ap", true, true);
    view += 2;
    await expired;
    mock.set("/approve", { ok: true, allow: true, remember: true });
    const accepted = actions.approve("ap", true, true);
    view += 2;
    await accepted;
    expect(mock.count("/live")).toBe(0);
    expect(core.notice()).toBe("");
    expect(core.live()?.pendingApproval?.id).toBe("ap");
    await actions.approve("ap", true, true);
    expect(core.live()?.pendingApproval).toBe(null);
    expect(core.notice()).toBe("已批准并记住，本次对话后续同类操作将自动允许");
    core.setNotice("");
  });

  test("a terminal transition drains one late trace on the next trace wake and goes idle", async () => {
    const { core } = createStateFixture();
    let seq = 0;
    let appended = false;
    const mock = createForgeMock({ routes: {
      "/mission/detail": () => ({ mission: missionFrame(++seq) }),
      "/mission/events": () => ({ events: [{ seq, ts: seq, actor: "system", type: "status", payload: {} }] }),
      "/mission/trace": () => ({ trace: appended
        ? [{ id: 1, attemptId: "a1", ts: 1, kind: "status", text: "merged" }]
        : [] }),
    } });
    core.commands.projects.set([{ id: "p", name: "P", root: "/tmp/p" }]);
    const state = createMission(core, { selectProject: core.setProject, refreshRunLists: async () => {} }, mock.api);
    await state.openMission("m1");
    await state.refreshActiveMission(true, false);
    expect(core.missionDetail()?.status).toBe("completed");
    expect(core.missionTrace()).toEqual([]);
    await state.refreshActiveMission(true, false);
    expect(state.syncMissionId()).toBe("m1");
    appended = true;
    await state.refreshActiveMission(false, true);
    expect(core.missionTrace().map((row) => row.text)).toEqual(["merged"]);
    expect(state.syncMissionId()).toBe(null);
    await state.refreshActiveMission();
    expect(mock.count("/mission/trace")).toBe(3);
    expect(mock.count("/mission/detail")).toBe(2);
  });

  test("a trace-only wake skips detail, and terminal trace failures retry from the last received ID", async () => {
    const { core } = createStateFixture();
    const reads: number[] = [];
    let details = 0;
    const mock = createForgeMock({ routes: {
      "/mission/detail": () => ({ mission: missionFrame(++details) }),
      "/mission/events": () => ({ events: [{ seq: details, ts: details, actor: "system", type: "status", payload: {} }] }),
      "/mission/trace": ({ since }) => {
        reads.push(since);
        if (reads.length === 3) throw new Error("bridge closed");
        return { trace: [{ id: reads.length, attemptId: "a1", ts: 1, kind: "text", text: "step" }] };
      },
    } });
    core.commands.projects.set([{ id: "p", name: "P", root: "/tmp/p" }]);
    const state = createMission(core, { selectProject: core.setProject, refreshRunLists: async () => {} }, mock.api);
    await state.openMission("m1");
    await state.refreshActiveMission(false, true);
    expect(details).toBe(1);
    await state.refreshActiveMission(true, false);
    expect(core.missionDetail()?.status).toBe("completed");
    expect(state.syncMissionId()).toBe("m1");
    await state.refreshActiveMission();
    expect(reads).toEqual([0, 1, 2, 2]);
    expect(core.missionTrace().map((item) => item.id)).toEqual([1, 2, 4]);
    expect(state.syncMissionId()).toBe(null);
  });
});
