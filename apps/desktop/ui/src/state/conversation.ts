import { batch, signal, type Accessor } from "nsh";
import { unsavedTurn } from "../lib/turns";
import type { ChatTurn, LiveRun, QueuedFollowUp, VerificationItem } from "../types";

/** Conversation state has one writer. Readers receive accessors without mutation methods. */
export function createConversationState() {
  const busy = signal(false);
  const currentRun = signal<string | null>(null);
  const selectedRun = signal<string | null>(null);
  const threadId = signal<string | null>(null);
  const currentPrompt = signal("");
  const turns = signal<ChatTurn[]>([]);
  const followUps = signal<QueuedFollowUp[]>([]);
  const live = signal<LiveRun | null>(null);

  const view = {
    busy: (() => busy()) as Accessor<boolean>,
    currentRun: (() => currentRun()) as Accessor<string | null>,
    selectedRun: (() => selectedRun()) as Accessor<string | null>,
    threadId: (() => threadId()) as Accessor<string | null>,
    currentPrompt: (() => currentPrompt()) as Accessor<string>,
    turns: (() => turns()) as Accessor<readonly ChatTurn[]>,
    followUps: (() => followUps()) as Accessor<readonly QueuedFollowUp[]>,
    live: (() => live()) as Accessor<LiveRun | null>,
  };

  function reset() {
    batch(() => {
      busy.set(false);
      currentRun.set(null);
      selectedRun.set(null);
      threadId.set(null);
      currentPrompt.set("");
      turns.set([]);
      followUps.set([]);
      live.set(null);
    });
  }

  function beginTurn(turn: ChatTurn) {
    batch(() => {
      currentPrompt.set(turn.prompt);
      busy.set(true);
      currentRun.set(null);
      live.set(null);
      turns.update((list) => [...list, turn]);
    });
  }

  function acceptTurn(turnId: string, runId: string, thread: string) {
    batch(() => {
      currentRun.set(runId);
      selectedRun.set(runId);
      threadId.set(thread);
      turns.update((list) => list.map((turn) => turn.id === turnId ? { ...turn, runId } : turn));
    });
  }

  function failTurn(turnId: string, error: string) {
    batch(() => {
      live.set(null);
      busy.set(false);
      turns.update((list) => list.map((turn) => turn.id === turnId
        ? { ...turn, live: false, running: false, status: "failed", error } : turn));
    });
  }

  function finishTurn(turn: ChatTurn) {
    turns.update((list) => {
      const index = list.map((item) => item.live).lastIndexOf(true);
      if (index < 0) return [...list, turn];
      const next = list.slice();
      next[index] = { ...turn, id: next[index].id };
      return next;
    });
  }

  function settleRun(thread?: string) {
    batch(() => {
      if (thread !== undefined) threadId.set(thread);
      live.set(null);
      busy.set(false);
    });
  }

  function failSave(runId: string, run: LiveRun) {
    if (currentRun() !== runId || !busy()) return;
    batch(() => {
      settleRun();
      turns.update((list) => {
        const index = list.map((turn) => turn.live).lastIndexOf(true);
        if (index < 0) return list;
        const next = list.slice();
        next[index] = unsavedTurn(next[index], run);
        return next;
      });
    });
  }

  function restoreSession(session: { runId: string; prompt: string; thread: string; frame: LiveRun | null }) {
    batch(() => {
      currentRun.set(session.runId);
      currentPrompt.set(session.prompt);
      threadId.set(session.thread);
      busy.set(!!session.frame?.running);
      live.set(session.frame);
    });
  }

  function openEmptyThread(thread: string) {
    batch(() => {
      reset();
      threadId.set(thread);
    });
  }

  function refreshTurn(runId: string, turn: ChatTurn) {
    turns.update((list) => {
      const next = list.slice();
      const index = next.map((item) => item.runId).lastIndexOf(runId);
      if (index >= 0) next[index] = { ...turn, id: next[index].id };
      else next.push(turn);
      return next;
    });
  }

  function recordVerification(turnId: string, runId: string, verification: VerificationItem) {
    turns.update((list) => list.map((turn) => turn.id === turnId || turn.runId === runId
      ? { ...turn, verification } : turn));
  }

  function removeChanges(runId: string, paths?: readonly string[]) {
    const cleared = paths === undefined ? null : new Set(paths);
    turns.update((list) => list.map((turn) => turn.runId === runId ? {
      ...turn,
      changes: cleared ? turn.changes.filter((change) => !cleared.has(change.path)) : [],
      files: cleared ? turn.files.filter((file) => !cleared.has(file.path)) : [],
    } : turn));
  }

  function markDelegated(runId: string) {
    turns.update((list) => list.map((turn) => turn.runId === runId && turn.plan
      ? { ...turn, plan: { ...turn.plan, delegated: true } } : turn));
  }

  function refreshElapsed(runId: string, elapsedMs: number, revision?: number) {
    if (currentRun() !== runId) return;
    live.update((run) => run && (revision === undefined || run.revision === revision)
      ? { ...run, elapsedMs: Math.max(run.elapsedMs, elapsedMs) } : run);
  }

  function tick(runId: string, now: number) {
    const run = live();
    if (run?.running && run.startedAt) refreshElapsed(runId, now - run.startedAt);
  }

  function resolvePending(field: "pendingApproval" | "pendingPlan" | "pendingQuestion", id: string) {
    live.update((run) => run?.[field]?.id === id ? { ...run, [field]: null } : run);
  }

  const commands = {
    reset, beginTurn, acceptTurn, failTurn, finishTurn, settleRun, failSave,
    restoreSession, openEmptyThread, refreshTurn, recordVerification, removeChanges, markDelegated,
    refreshElapsed, tick, resolvePending,
    beginHistory: () => live.set(null),
    selectRun: (runId: string) => selectedRun.set(runId),
    restoreHistory: (history: readonly ChatTurn[]) => turns.set([...history]),
    publishLive: (frame: LiveRun | null) => live.set(frame),
    restoreFollowUps: (queue: readonly QueuedFollowUp[]) => followUps.set([...queue]),
    enqueueFollowUp: (item: QueuedFollowUp) => followUps.update((list) => [...list, item]),
    retryFollowUp: (item: QueuedFollowUp) => followUps.update((list) => [item, ...list]),
    removeFollowUp: (id: string) => followUps.update((list) => list.filter((item) => item.id !== id)),
    shiftFollowUp: () => followUps.update((list) => list.slice(1)),
  };
  return { view, commands };
}

export type ConversationView = ReturnType<typeof createConversationState>["view"];
export type ConversationCommands = ReturnType<typeof createConversationState>["commands"];
export type TimelineCommands = Pick<ConversationCommands, "recordVerification" | "removeChanges">;
export type LiveCommands = Pick<ConversationCommands, "publishLive" | "refreshElapsed" | "resolvePending">;
