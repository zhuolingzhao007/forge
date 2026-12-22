import { describe, expect, test } from "nsh/test";
import {
  buildInspectorModel,
  type InspectorInput,
} from "../../src/components/inspector/presenter";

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
      tools: [],
      contexts: [],
      hasRun: false,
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
          skills: ["review-changes"],
        } as any,
        {
          live: false,
          files: [{ path: "src/shared.ts", tool: "write_file" }, { path: "src/turn.ts", tool: "edit_file" }],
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
    // shared.ts keeps the first source (team edit_file) while its diff stats come from the last turn change.
    expect(model.files[0].tool).toBe("edit_file");
    expect(model.files[0]).toMatchObject({ add: 0, del: 0 });
    expect(model.files[2]).toMatchObject({ add: 2, del: 1 });
    expect(model.hasRun).toBe(true);
    expect(model.fileCount).toBe(4);
  });

  test("derives tool usage counts sorted by count then name, including failures", () => {
    const model = buildInspectorModel(
      emptyInput({
        turns: [
          {
            live: false,
            files: [],
            changes: [],
            tools: [
              { name: "read_file", arg: "a.ts", state: "done" },
              { name: "read_file", arg: "b.ts", state: "failed" },
              { name: "edit_file", arg: "c.ts · 1 edit", state: "done" },
            ],
            skills: [],
          } as any,
        ],
        teamRun: {
          tasks: [{ tools: [{ name: "edit_file", arg: "d.ts · 1 edit", state: "done" }, { name: "run_command", arg: "cargo test", state: "failed" }] }],
        } as any,
      }),
    );
    expect(model.tools).toEqual([
      { name: "edit_file", count: 2, failed: 0 },
      { name: "read_file", count: 2, failed: 1 },
      { name: "run_command", count: 1, failed: 1 },
    ]);
    expect(model.toolCount).toBe(5);
  });

  test("derives context chips from enabled skills and codegraph tool calls", () => {
    const model = buildInspectorModel(
      emptyInput({
        turns: [
          { live: false, files: [], changes: [], tools: [{ name: "codegraph_context", state: "done" }], skills: ["a", "b", "a"] } as any,
        ],
        teamRun: {
          plan: { tasks: [{ skills: ["b", "c"] }] },
          tasks: [{ tools: [{ name: "engineering_context", state: "done" }, { name: "engineering_context", state: "failed" }] }],
        } as any,
      }),
    );
    expect(model.contexts).toEqual([
      { kind: "skill", name: "a", count: 0 },
      { kind: "skill", name: "b", count: 0 },
      { kind: "skill", name: "c", count: 0 },
      { kind: "codegraph", name: "engineering_context", count: 2 },
      { kind: "codegraph", name: "codegraph_context", count: 1 },
    ]);
  });

  test("team acceptance criteria follow task statuses", () => {
    const baseTeam = {
      tasks: [],
      plan: {
        acceptanceCriteria: [
          { id: "a1", description: "all succeeded" },
          { id: "a2", description: "has failure" },
          { id: "a3", description: "running" },
          { id: "a4", description: "unassigned" },
        ],
      },
    };
    const model = buildInspectorModel(
      emptyInput({
        teamRun: {
          ...baseTeam,
          tasks: [
            { acceptanceIds: ["a1"], status: "succeeded" },
            { acceptanceIds: ["a1"], status: "succeeded" },
            { acceptanceIds: ["a2"], status: "succeeded" },
            { acceptanceIds: ["a2"], status: "failed" },
            { acceptanceIds: ["a3"], status: "running" },
          ],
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
