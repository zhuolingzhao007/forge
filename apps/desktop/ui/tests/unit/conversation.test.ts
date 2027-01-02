import { describe, expect, test } from "nsh/test";
import { emptyTurn } from "../../src/lib/turns";
import { createConversationState } from "../../src/state/conversation";
import type { LiveRun } from "../../src/types";

const frame: LiveRun = {
  running: true, revision: 3, status: "running", text: "answer", tools: [], error: null,
  usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0, costUsd: 0 },
  model: "test", sessionId: "session", threadId: "thread", startedAt: 100, finishedAt: null,
  elapsedMs: 20, pendingApproval: { id: "new", tool: "edit", summary: "edit", path: "a.ts" },
};

describe("Conversation ownership", () => {
  test("a finished or unsaved turn retains the live card identity and streamed answer", () => {
    const { view, commands } = createConversationState();
    commands.beginTurn(emptyTurn("card", "question"));
    commands.acceptTurn("card", "run", "thread");
    commands.publishLive(frame);
    commands.failSave("background", { ...frame, error: "wrong run" });
    expect(view.busy()).toBe(true);
    commands.failSave("run", { ...frame, error: "disk busy", running: false, saveFailed: true });
    expect(view.busy()).toBe(false);
    expect(view.live()).toBe(null);
    expect(view.turns()[0].id).toBe("card");
    expect(view.turns()[0].text).toBe("answer");
    expect(view.turns()[0].error).toBe("disk busy");

    commands.beginTurn(emptyTurn("next-card", "continue"));
    commands.acceptTurn("next-card", "next-run", "thread");
    commands.finishTurn({ ...emptyTurn("persisted-id", "continue"), runId: "next-run", live: false, running: false });
    commands.settleRun("thread");
    expect(view.turns().map((turn) => turn.id)).toEqual(["card", "next-card"]);
    expect(view.currentRun()).toBe("next-run");
    expect(view.busy()).toBe(false);
  });

  test("elapsed and pending-input updates reject another run, revision or request", () => {
    const { view, commands } = createConversationState();
    commands.restoreSession({ runId: "run", thread: "thread", prompt: "question", frame });
    commands.refreshElapsed("other", 500, 3);
    commands.refreshElapsed("run", 500, 2);
    commands.resolvePending("pendingApproval", "old");
    expect(view.live()?.elapsedMs).toBe(20);
    expect(view.live()?.pendingApproval?.id).toBe("new");
    commands.refreshElapsed("run", 15, 3);
    expect(view.live()?.elapsedMs).toBe(20);
    commands.tick("run", 250);
    expect(view.live()?.elapsedMs).toBe(150);
    commands.resolvePending("pendingApproval", "new");
    expect(view.live()?.pendingApproval).toBe(null);
    commands.openEmptyThread("next-thread");
    expect(view.threadId()).toBe("next-thread");
    expect(view.currentRun()).toBe(null);
    expect(view.busy()).toBe(false);
    expect(view.live()).toBe(null);
  });
});
