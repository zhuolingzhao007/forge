import { describe, expect, test } from "nsh/test";
import {
  buildInspectorModel,
  type InspectorInput,
} from "../../src/components/rightpanel/presenter";

function emptyInput(overrides: Partial<InspectorInput> = {}): InspectorInput {
  return {
    teamRun: null,
    live: null,
    busy: false,
    selectedRun: null,
    runMeta: null,
    turns: [],
    teamChanges: [],
    report: null,
    verification: [],
    files: [],
    usage: null,
    plan: null,
    ...overrides,
  };
}

const DIFF = ["--- a/a.ts", "+++ b/a.ts", "@@ -1 +1,2 @@", "-x", "+y", "+z"].join("\n");

describe("buildInspectorModel", () => {
  test("empty input yields an empty, idle model", () => {
    const model = buildInspectorModel(emptyInput());
    expect(model).toEqual({
      files: [],
      criteria: [],
      attention: [],
      hasRun: false,
      status: "idle",
      title: "",
      roundCount: 0,
      verificationOutcome: null,
      verificationLevel: null,
      durationMs: 0,
      toolCount: 0,
      tokenCount: 0,
      costUsd: 0,
      fileCount: 0,
    });
  });

  test("collects edited files from turns, live tools, team tasks and run files with first-wins order", () => {
    const input = emptyInput({
      teamRun: {
        tasks: [
          {
            tools: [
              { name: "edit_file", arg: "src/shared.ts · 1 edit", state: "done" },
              { name: "read_file", arg: "src/no.ts", state: "done" },
              { name: "write_file", arg: "src/team.ts", state: "failed" },
            ],
          },
        ],
      } as any,
      turns: [
        {
          live: true,
          files: [],
          changes: [],
          tools: [],
          skills: [],
        } as any,
        {
          live: false,
          files: [
            { path: "src/shared.ts", tool: "write_file" },
            { path: "src/turn.ts", tool: "edit_file" },
          ],
          changes: [{ path: "src/turn.ts", diff: DIFF, tool: "edit_file" }],
          tools: [],
        } as any,
      ],
      live: {
        tools: [{ name: "replace_symbol_body", arg: "src/live.ts · 1 edit", state: "done" }],
      } as any,
      files: [{ path: "src/report.ts", tool: "write_file" }],
    });
    const model = buildInspectorModel(input);
    expect(model.files.map((f) => f.path)).toEqual(["src/shared.ts", "src/live.ts", "src/turn.ts", "src/report.ts"]);
    expect(model.files[0].tool).toBe("edit_file");
    expect(model.files[0]).toMatchObject({ add: 0, del: 0 });
    expect(model.files[2]).toMatchObject({ add: 2, del: 1 });
    expect(model.hasRun).toBe(true);
    expect(model.fileCount).toBe(4);
  });

  test("derives status, title, round count and last verification", () => {
    const runMeta = { id: "r1", request: "修复登录页", status: "completed", strategy: "focused", createdAt: 1, updatedAt: 2 };
    const model = buildInspectorModel(
      emptyInput({
        runMeta: runMeta as any,
        turns: [
          { live: false, prompt: "修复登录页", files: [], changes: [], tools: [] } as any,
          { live: false, files: [], changes: [], tools: [] } as any,
        ],
        verification: [
          { outcome: "failed", level: "L1", result: {} },
          { outcome: "passed", level: "L2", result: {} },
        ],
      }),
    );
    expect(model.status).toBe("completed");
    expect(model.title).toBe("修复登录页");
    expect(model.roundCount).toBe(2);
    expect(model.verificationOutcome).toBe("passed");
    expect(model.verificationLevel).toBe("L2");
    expect(model.attention).toEqual([]);

    const running = buildInspectorModel(emptyInput({ live: { running: true, status: "x", tools: [] } as any }));
    expect(running.status).toBe("running");
    expect(running.title).toBe("");
    expect(running.roundCount).toBe(0);

    const team = buildInspectorModel(
      emptyInput({ teamRun: { objective: "并行修复", status: "running", running: true, tasks: [] } as any }),
    );
    expect(team.status).toBe("running");
    expect(team.title).toBe("并行修复");
  });

  test("attention surfaces pending approval, question and plan from the live run", () => {
    const model = buildInspectorModel(
      emptyInput({
        live: {
          running: true,
          tools: [],
          pendingApproval: { id: "a1", tool: "write_file", path: "src/a.ts", summary: "write a.ts" },
          pendingQuestion: { id: "q1", question: "用哪个数据库？", options: ["pg"], allowFreeText: true },
          pendingPlan: { id: "p1", plan: { objective: "重构登录流程" } },
        } as any,
      }),
    );
    expect(model.attention.map((a) => a.kind)).toEqual(["approval", "question", "plan"]);
    expect(model.attention[0].label).toBe("等待审批：write_file · src/a.ts");
    expect(model.attention[0].detail).toBe("write a.ts");
    expect(model.attention[1].label).toBe("等待你的回答");
    expect(model.attention[1].detail).toBe("用哪个数据库？");
    expect(model.attention[2].label).toBe("计划等待批准");
    expect(model.attention[2].detail).toBe("重构登录流程");
  });

  test("attention reports interrupted runs only when idle and not running", () => {
    const runMeta = { id: "r1", status: "paused", request: "x", strategy: "focused" };
    const interrupted = buildInspectorModel(emptyInput({ runMeta: runMeta as any }));
    expect(interrupted.attention.map((a) => a.kind)).toEqual(["interrupted"]);
    expect(interrupted.attention[0].label).toBe("上次运行被中断");

    expect(buildInspectorModel(emptyInput({ runMeta: runMeta as any, busy: true })).attention).toEqual([]);
    expect(
      buildInspectorModel(emptyInput({ runMeta: runMeta as any, live: { running: true, tools: [] } as any })).attention,
    ).toEqual([]);
    expect(
      buildInspectorModel(emptyInput({ runMeta: runMeta as any, teamRun: { tasks: [] } as any })).attention,
    ).toEqual([]);
  });

  test("attention reports failed verification, failed tools and unverified edits", () => {
    const failedTool = { name: "edit_file", arg: "src/a.ts", state: "failed" };
    const model = buildInspectorModel(
      emptyInput({
        runMeta: { id: "r1", status: "completed", request: "x", strategy: "focused" } as any,
        turns: [
          {
            live: false,
            files: [{ path: "src/a.ts", tool: "edit_file" }],
            changes: [{ path: "src/a.ts", diff: DIFF, tool: "edit_file" }],
            tools: [failedTool],
          } as any,
        ],
        verification: [{ outcome: "failed", level: "L2", result: {} }],
      }),
    );
    expect(model.attention.map((a) => a.kind)).toEqual(["verification_failed", "failed_tools"]);
    expect(model.attention[0].label).toBe("验证未通过（L2）");
    expect(model.attention[1].label).toBe("1 个工具调用失败");
    expect(model.attention[1].detail).toBe("edit_file");

    const unverified = buildInspectorModel(
      emptyInput({
        runMeta: { id: "r1", status: "completed", request: "x", strategy: "focused" } as any,
        turns: [
          {
            live: false,
            files: [{ path: "src/a.ts", tool: "edit_file" }, { path: "src/b.ts", tool: "write_file" }],
            changes: [],
            tools: [],
          } as any,
        ],
      }),
    );
    expect(unverified.attention.map((a) => a.kind)).toEqual(["unverified"]);
    expect(unverified.attention[0].label).toBe("已修改 2 个文件，尚未验证");

    const verified = buildInspectorModel(
      emptyInput({
        runMeta: { id: "r1", status: "completed", request: "x", strategy: "focused" } as any,
        turns: [{ live: false, files: [{ path: "src/a.ts", tool: "edit_file" }], changes: [], tools: [] } as any],
        verification: [{ outcome: "passed", level: "L1", result: {} }],
      }),
    );
    expect(verified.attention).toEqual([]);
  });

  test("team acceptance criteria follow task statuses", () => {
    const model = buildInspectorModel(
      emptyInput({
        teamRun: {
          tasks: [
            { acceptanceIds: ["a1"], status: "succeeded" },
            { acceptanceIds: ["a1"], status: "succeeded" },
            { acceptanceIds: ["a2"], status: "succeeded" },
            { acceptanceIds: ["a2"], status: "failed" },
            { acceptanceIds: ["a3"], status: "running" },
          ],
          plan: {
            acceptanceCriteria: [
              { id: "a1", description: "all succeeded" },
              { id: "a2", description: "has failure" },
              { id: "a3", description: "running" },
              { id: "a4", description: "unassigned" },
            ],
          },
        } as any,
      }),
    );
    expect(model.criteria).toEqual([
      { id: "a1", description: "all succeeded", state: "done" },
      { id: "a2", description: "has failure", state: "fail" },
      { id: "a3", description: "running", state: "active" },
      { id: "a4", description: "unassigned", state: "pending" },
    ]);
  });

  test("chat plan acceptance criteria follow the last verification or busy state", () => {
    const plan = { plan: { acceptanceCriteria: [{ id: "c1", description: "passes" }] } } as any;
    const criteria = (verification: any[], busy: boolean) =>
      buildInspectorModel(emptyInput({ plan, verification, busy })).criteria;
    expect(criteria([{ outcome: "failed", level: "L1", result: {} }, { outcome: "passed", level: "L2", result: {} }], false))
      .toEqual([{ id: "c1", description: "passes", state: "done" }]);
    expect(criteria([{ outcome: "failed", level: "L1", result: {} }], false))
      .toEqual([{ id: "c1", description: "passes", state: "fail" }]);
    expect(criteria([], true)).toEqual([{ id: "c1", description: "passes", state: "active" }]);
    expect(criteria([], false)).toEqual([{ id: "c1", description: "passes", state: "pending" }]);
    expect(buildInspectorModel(emptyInput()).criteria).toEqual([]);
  });

  test("totals sum turns, live runs and team tasks; fall back to report/usage without turns", () => {
    const usage = (total: number, costUsd: number) => ({ total, costUsd } as any);
    const model = buildInspectorModel(
      emptyInput({
        turns: [
          { live: true, files: [], changes: [], tools: [], skills: [] } as any,
          {
            live: false,
            elapsedMs: 200,
            tools: [{ name: "read_file", state: "done" }],
            usage: usage(100, 0.01),
            files: [],
            changes: [],
            skills: [],
          } as any,
        ],
        live: { elapsedMs: 50, tools: [{ name: "run_command" }], usage: usage(40, 0.02) } as any,
        teamRun: {
          elapsedMs: 300,
          tasks: [{ tools: [{ name: "read_file" }], usage: usage(10, 0.001) }],
        } as any,
      }),
    );
    expect(model.durationMs).toBe(550);
    expect(model.toolCount).toBe(3);
    expect(model.tokenCount).toBe(150);
    expect(Math.round(model.costUsd * 1000)).toBe(31);

    const fallback = buildInspectorModel(
      emptyInput({
        report: { wall_time_ms: 900, tool_calls: 7, files_changed: 3 } as any,
        usage: usage(500, 0.25),
      }),
    );
    expect(fallback.durationMs).toBe(900);
    expect(fallback.toolCount).toBe(7);
    expect(fallback.tokenCount).toBe(500);
    expect(fallback.costUsd).toBe(0.25);
    expect(fallback.fileCount).toBe(3);
  });
});
