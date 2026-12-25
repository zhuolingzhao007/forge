import { describe, expect, test } from "nsh/test";
import { missionApprovalItems } from "../../src/lib/approvalReview";
import {
  activeTasks,
  autonomyForMode,
  buildTeamSegments,
  changedFilesOf,
  confirmModeLabel,
  confirmModeOf,
  currentGates,
  formatCostUsd,
  formatVerifyDuration,
  formatTokens,
  openInboxItems,
  traceToSteps,
  verificationChipLabel,
  verificationChipTone,
} from "../../src/lib/timeline";
import type { MissionDetail, MissionTraceItem } from "../../src/types";

function mission(overrides: Partial<MissionDetail> = {}): MissionDetail {
  return {
    id: "m1",
    projectId: "p1",
    parentId: null,
    forkSeq: null,
    title: "做工具",
    objective: "实现 todo.py",
    pipeline: "quick",
    autonomy: 1,
    status: "running",
    pauseReason: null,
    priority: 0,
    policy: {},
    budget: {},
    playbookId: null,
    triggerId: null,
    stages: [
      { id: "quick:plan", kind: "plan", seq: 0, status: "passed", iteration: 0, checkpoint: null },
      { id: "quick:implement", kind: "implement", seq: 1, status: "running", iteration: 0, checkpoint: null },
      { id: "quick:deliver", kind: "deliver", seq: 2, status: "pending", iteration: 0, checkpoint: null },
    ],
    tasks: [],
    attempts: [],
    gates: [],
    inbox: [],
    messages: [],
    createdAt: 1000,
    updatedAt: 2000,
    finishedAt: null,
    lastSeq: 10,
    eventCount: 10,
    ...overrides,
  };
}

describe("mission timeline presenter", () => {
  test("excludes stale/superseded tasks from progress and changed files", () => {
    const m = mission({
      tasks: [
        { id: "T1", planVersion: 1, status: "merged", risk: "low", verifyLevel: 2, attempts: 1, branch: null, est: {}, card: { id: "T1", objective: "a", kind: "feature", acIds: [], dependsOn: [], readScope: [], writeScope: ["a.py"], contracts: {}, risk: "low", verifyLevel: 2, profile: "worker", est: {} } },
        { id: "T2", planVersion: 1, status: "stale", risk: "low", verifyLevel: 2, attempts: 0, branch: null, est: {}, card: { id: "T2", objective: "b", kind: "feature", acIds: [], dependsOn: [], readScope: [], writeScope: ["b.py"], contracts: {}, risk: "low", verifyLevel: 2, profile: "worker", est: {} } },
      ],
    });
    expect(activeTasks(m).length).toBe(1);
    expect(changedFilesOf(m.attempts, activeTasks(m))).toEqual(["a.py"]);
  });

  test("currentGates keeps only latest iteration and ignores stale history", () => {
    const m = mission({
      stages: [
        { id: "quick:plan", kind: "plan", seq: 0, status: "gating", iteration: 1, checkpoint: null },
      ],
      gates: [
        { id: "quick:plan:i0:g1", stageId: "quick:plan", seq: 1, kind: "mechanical", name: "plan_lint", status: "failed", attempt: 0, result: null, decidedBy: null },
        { id: "quick:plan:i1:g1", stageId: "quick:plan", seq: 1, kind: "mechanical", name: "plan_lint", status: "passed", attempt: 0, result: null, decidedBy: null },
        { id: "quick:plan:i1:g2", stageId: "quick:plan", seq: 2, kind: "human", name: "plan_approval", status: "waiting_human", attempt: 0, result: null, decidedBy: null },
      ],
    });
    const gates = currentGates(m);
    expect(gates.find((g) => g.name === "plan_lint")?.status).toBe("passed");
    expect(gates.find((g) => g.name === "plan_approval")?.status).toBe("waiting_human");
  });

  test("traceToSteps merges adjacent text flushes and hides planner JSON prose", () => {
    const trace: MissionTraceItem[] = [
      { id: 1, attemptId: "planner:quick:plan", ts: 10, kind: "text", tool: null, text: '{"tasks":[{"id":' },
      { id: 2, attemptId: "planner:quick:plan", ts: 20, kind: "text", tool: null, text: '"T1"}]}' },
      { id: 3, attemptId: "T1-a1", ts: 30, kind: "text", tool: null, text: "I'll start by inspecting" },
      { id: 4, attemptId: "T1-a1", ts: 300, kind: "text", tool: null, text: "the workspace and then implement" },
      { id: 5, attemptId: "T1-a1", ts: 500, kind: "tool", tool: "write_file", text: "todo.py" },
      { id: 6, attemptId: "T1-a1", ts: 700, kind: "tool", tool: "run_command", text: "python3 -m unittest" },
      { id: 7, attemptId: "T1-a1", ts: 900, kind: "steer", tool: null, text: "↳ 收到你的补充指令：先写测试" },
    ];
    const steps = traceToSteps(trace);
    const texts = steps.filter((s) => s.kind === "text");
    expect(texts.length).toBe(1);
    expect((texts[0] as { text: string }).text).toContain("I'll start by inspecting the workspace and then implement");
    const tools = steps.find((s) => s.kind === "tools") as { tools: unknown[] };
    expect(tools.tools.length).toBe(2);
    expect(steps.some((s) => s.kind === "steer")).toBe(true);
  });

  test("confirm modes labels and autonomy mapping", () => {
    expect(confirmModeLabel("auto")).toBe("全自动执行");
    expect(confirmModeLabel("key")).toBe("关键节点确认");
    expect(autonomyForMode("auto")).toBe(3);
    expect(autonomyForMode("strict")).toBe(0);
    expect(confirmModeOf(mission({ policy: { confirmMode: "auto" } }))).toBe("auto");
    expect(formatTokens(123456)).toBe("12.3 万 tokens");
    expect(formatCostUsd(0.136)).toBe("$0.14");
  });

  test("buildTeamSegments renders user messages as bubbles and groups attempts without stale tasks", () => {
    const m = mission({
      status: "completed",
      messages: [{ role: "user", text: "再加一个 export 命令", ts: 5000 }],
      tasks: [
        { id: "T1", planVersion: 1, status: "merged", risk: "low", verifyLevel: 2, attempts: 1, branch: null, est: {}, card: { id: "T1", objective: "实现核心", kind: "feature", acIds: [], dependsOn: [], readScope: [], writeScope: ["todo.py"], contracts: {}, risk: "low", verifyLevel: 2, profile: "worker", est: {} } },
        { id: "T4", planVersion: 2, status: "running", risk: "low", verifyLevel: 2, attempts: 1, branch: null, est: {}, card: { id: "T4", objective: "加导出", kind: "feature", acIds: [], dependsOn: [], readScope: [], writeScope: ["todo.py"], contracts: {}, risk: "low", verifyLevel: 2, profile: "worker", est: {} } },
      ],
      attempts: [
        { id: "T1-a1", taskId: "T1", stageId: "quick:implement", role: "worker", profile: "worker", model: null, variant: null, status: "accepted", runId: null, tokens: 100, cost: 0.01, changedFiles: ["todo.py"], summary: "已完成核心", startedAt: 2000 },
        { id: "T4-a1", taskId: "T4", stageId: "quick:implement", role: "worker", profile: "worker", model: null, variant: null, status: "running", runId: null, tokens: 0, cost: 0, startedAt: 5200 },
      ],
    });
    const segs = buildTeamSegments(m, [], {});
    const users = segs.filter((s) => s.kind === "user");
    expect(users.length).toBe(2);
    expect((users[1] as { text: string }).text).toBe("再加一个 export 命令");
    const rounds = segs.filter((s) => s.kind === "workers");
    expect(rounds.length).toBe(2);
  });

  test("openInboxItems ignores resolved and non-actionable items", () => {
    const m = mission({
      inbox: [
        { id: "i1", kind: "approval", blocking: true, payload: { gateId: "g1", name: "plan_approval" }, status: "answered", answer: null, createdAt: 1, answeredAt: 2 },
        { id: "i2", kind: "tool_approval", blocking: true, payload: { tool: "run_command" }, status: "open", answer: null, createdAt: 1, answeredAt: null },
        { id: "i3", kind: "planner_error", blocking: true, payload: { error: "x" }, status: "open", answer: null, createdAt: 1, answeredAt: null },
      ],
    });
    expect(openInboxItems(m).map((i) => i.id)).toEqual(["i2"]);
  });
});

describe("verification badge helpers", () => {
  test("labels, tones and durations for verification records", () => {
    const passed = {
      level: "L2", passed: true, skipped: false, outcome: "passed", durationMs: 1500, summary: "ok",
      checks: [],
    };
    expect(verificationChipLabel(passed)).toBe("L2 验证通过");
    expect(verificationChipTone(passed)).toBe("success");
    expect(verificationChipLabel({ ...passed, passed: false, outcome: "failed" })).toBe("L2 验证未通过");
    expect(verificationChipTone({ ...passed, passed: false })).toBe("danger");
    expect(verificationChipLabel({ ...passed, skipped: true })).toBe("L2 验证跳过");
    expect(verificationChipTone({ ...passed, skipped: true })).toBe("default");
    expect(verificationChipLabel(null)).toBe("");
    expect(formatVerifyDuration(450)).toBe("450ms");
    expect(formatVerifyDuration(2300)).toBe("2.3s");
    expect(formatVerifyDuration(0)).toBe("");
  });
});

describe("missionApprovalItems triage visibility", () => {
  test("surfaces open triage/env/replan/planner_error inbox items", () => {
    const m = mission({
      inbox: [
        {
          id: "inbox-triage-1",
          kind: "triage",
          blocking: true,
          payload: { category: "unknown", reason: "worker produced no file changes", taskId: "T3" },
          status: "open",
          answer: null,
          createdAt: 1,
          answeredAt: null,
        },
        {
          id: "inbox-env-1",
          kind: "env",
          blocking: true,
          payload: { reason: "port busy", taskId: "T1" },
          status: "open",
          answer: null,
          createdAt: 2,
          answeredAt: null,
        },
      ],
    });
    const items = missionApprovalItems(m);
    expect(items.map((i) => i.inboxId)).toEqual(["inbox-triage-1", "inbox-env-1"]);
    expect(items.map((i) => i.inboxKind)).toEqual(["triage", "env"]);
  });
});
