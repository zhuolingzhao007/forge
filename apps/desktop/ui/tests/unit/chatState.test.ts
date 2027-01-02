import { describe, expect, test } from "nsh/test";
import { emptyTurn } from "../../src/lib/turns";
import { createChat } from "../../src/state/chat";
import type { RunDetail, RunRow } from "../../src/types";
import type { AgentLane } from "../../src/types/agentTeam";
import { createForgeMock, type MockRoutes } from "../support/forgeMock";
import { createStateFixture } from "../support/stateFixture";

const project = { id: "project", name: "Project", root: "/tmp/conversation-state-test" };
const lane = (threadId: string): AgentLane => ({
  id: "lane-" + threadId, projectId: project.id, agentId: "agent-" + threadId,
  title: threadId, threadId, createdAt: 1, updatedAt: 1,
});
const row = (id: string, threadId: string): RunRow => ({
  id, threadId, projectId: project.id, project: project.name, request: id,
  status: "completed", strategy: "focused", createdAt: 1,
});
const detail = (id: string, threadId: string, status = "completed"): RunDetail => ({
  run: { id, projectId: project.id, request: id, status, strategy: "focused", createdAt: 1, updatedAt: 1 },
  events: [], report: null, toolCalls: [], files: [], verification: [], plan: null,
  transcript: "answer-" + id, threadId, attachments: [], usage: null, model: "test",
});

function fixture(routes: MockRoutes = {}) {
  const { core, conversation } = createStateFixture();
  const mock = createForgeMock({ routes });
  core.commands.projects.set([project]);
  core.setProject(project);
  const chat = createChat(core, {
    clearAttachments: () => core.commands.attachments.set([]), resetMission() {}, forgetDelegations() {},
    openDelegation: async () => {}, selectProject: () => {}, refreshRunLists: async () => {},
  }, conversation, mock.api);
  return { core, conversation, mock, chat };
}

describe("Chat state boundaries", () => {
  test("switching lanes preserves queued follow-ups for their original thread", async () => {
    const { core, conversation, chat } = fixture({
      "/events": ({ run_id }) => detail(run_id, run_id === "run-a" ? "a" : "b"),
    });
    core.replaceRuns([row("run-a", "a"), row("run-b", "b")]);
    await chat.loadRun("a");
    conversation.beginTurn(emptyTurn("live-a", "working"));
    conversation.acceptTurn("live-a", "active-a", "a");
    core.setDraft("continue a");
    chat.queueFollowUp();
    await chat.openAgentConversation(lane("b"), () => true);
    expect(core.threadId()).toBe("b");
    expect(core.followUps()).toEqual([]);
    await chat.openAgentConversation(lane("a"), () => true);
    expect(core.followUps().map((item) => item.text)).toEqual(["continue a"]);
  });

  test("late lane history cannot change the latest selection or its agent", async () => {
    let release!: () => void;
    const pending = new Promise<void>((resolve) => { release = resolve; });
    const { core, chat } = fixture({
      "/events": async ({ run_id }) => {
        if (run_id === "run-a") await pending;
        return detail(run_id, run_id === "run-a" ? "a" : "b");
      },
    });
    core.replaceRuns([row("run-a", "a"), row("run-b", "b")]);
    const opening = chat.openAgentConversation(lane("a"), () => true);
    await chat.openAgentConversation(lane("b"), () => true);
    release();
    await opening;
    expect(core.threadId()).toBe("b");
    expect(core.agent()).toBe("agent-b");
    expect(core.turns().map((turn) => turn.runId)).toEqual(["run-b"]);
  });

  test("an invalidated lane cannot apply history while its replacement is still opening", async () => {
    let release!: () => void;
    const pending = new Promise<void>((resolve) => { release = resolve; });
    const { core, chat } = fixture({
      "/events": async () => { await pending; return detail("run-a", "a"); },
    });
    core.replaceRuns([row("run-a", "a")]);
    let selected = true;
    const opening = chat.openAgentConversation(lane("a"), () => selected);
    selected = false;
    release();
    await opening;
    expect(core.selectedRun()).toBe(null);
    expect(core.turns()).toEqual([]);
  });

  test("cancellation settles the selected turn only after its durable terminal result", async () => {
    const { core, conversation, chat, mock } = fixture({
      "/cancel": { ok: true }, "/events": detail("run-a", "a", "cancelled"),
    });
    conversation.beginTurn(emptyTurn("card-a", "question"));
    conversation.acceptTurn("card-a", "run-a", "a");
    core.setActiveRuns(["run-a"]);
    await chat.cancel();
    expect(mock.last("/cancel")?.body.run_id).toBe("run-a");
    expect(core.busy()).toBe(true);
    await chat.finishRun("run-a");
    expect(core.busy()).toBe(false);
    expect(core.activeRuns()).toEqual([]);
    expect(core.turns()[0].id).toBe("card-a");
    expect(core.turns()[0].status).toBe("cancelled");
    core.setNotice("");
  });
});
