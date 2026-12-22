import { describe, expect, test } from "nsh/test";
import { normalizeTeamPlan } from "../../src/lib/teamPlan";

describe("normalizeTeamPlan", () => {
  test("returns null for non-object input", () => {
    expect(normalizeTeamPlan(null)).toBeNull();
    expect(normalizeTeamPlan(undefined)).toBeNull();
    expect(normalizeTeamPlan("plan")).toBeNull();
    expect(normalizeTeamPlan(42)).toBeNull();
  });

  test("normalizes camelCase team plans and fills defaults", () => {
    const plan = normalizeTeamPlan({
      objective: "ship it",
      acceptanceCriteria: [{ id: "a1", description: "works" }],
      tasks: [
        { id: "t1", objective: "build", dependsOn: [], skills: ["rust"], kind: "implement", writeScope: ["crates/**"], resources: ["heavy_build"], isolation: "worktree", acceptanceIds: ["a1"] },
        { objective: "no id" },
      ],
    });
    expect(plan).not.toBeNull();
    expect(plan!.objective).toBe("ship it");
    expect(plan!.acceptanceCriteria).toEqual([{ id: "a1", description: "works" }]);
    expect(plan!.tasks[0]).toEqual({
      id: "t1",
      objective: "build",
      dependsOn: [],
      skills: ["rust"],
      kind: "implement",
      writeScope: ["crates/**"],
      resources: ["heavy_build"],
      isolation: "worktree",
      acceptanceIds: ["a1"],
    });
    expect(plan!.tasks[1].id).toBe("task-2");
    expect(plan!.tasks[1].objective).toBe("no id");
    expect(plan!.tasks[1].kind).toBe("implement");
    expect(plan!.tasks[1].isolation).toBe("shared");
    expect(plan!.tasks[1].writeScope).toEqual([]);
  });

  test("accepts a model ProposedPlan with snake_case fields and wrapped { plan }", () => {
    const plan = normalizeTeamPlan({
      plan: {
        objective: "wrapped",
        acceptance_criteria: [{ id: "c1", description: "checked" }],
        tasks: [
          { localId: "api", objective: "endpoint", depends_on: ["db"], write_scope: ["src/api/**"], acceptance_ids: ["c1"] },
          { localId: "db", objective: "schema" },
        ],
      },
    });
    expect(plan!.objective).toBe("wrapped");
    expect(plan!.acceptanceCriteria).toEqual([{ id: "c1", description: "checked" }]);
    expect(plan!.tasks.map((t) => t.id)).toEqual(["api", "db"]);
    expect(plan!.tasks[0].dependsOn).toEqual(["db"]);
    expect(plan!.tasks[0].writeScope).toEqual(["src/api/**"]);
    expect(plan!.tasks[0].acceptanceIds).toEqual(["c1"]);
  });

  test("coerces non-string list items and tolerates garbage entries", () => {
    const plan = normalizeTeamPlan({
      objective: 123,
      tasks: [null, { id: 7, dependsOn: "db", skills: [1, 2] }],
    });
    expect(plan!.objective).toBe("123");
    expect(plan!.tasks[0].id).toBe("task-1");
    expect(plan!.tasks[0].dependsOn).toEqual([]);
    expect(plan!.tasks[1].id).toBe("7");
    expect(plan!.tasks[1].skills).toEqual(["1", "2"]);
  });

  test("empty object still normalizes to an empty plan", () => {
    expect(normalizeTeamPlan({})).toEqual({ objective: "", acceptanceCriteria: [], tasks: [] });
  });

  test("keeps optional per-task agent presets", () => {
    const plan = normalizeTeamPlan({
      tasks: [{ id: "a", objective: "A", agent: " nsh-engineer " }, { id: "b", objective: "B", agent: "auto" }],
    });
    expect(plan!.tasks[0].agent).toBe("nsh-engineer");
    expect(plan!.tasks[1].agent).toBeUndefined();
  });

  test("keeps contracts and task consumes", () => {
    const plan = normalizeTeamPlan({
      contracts: [
        { id: "api", owner: "contract", version: "v1", paths: ["src/types.ts"], frozen: false },
        { id: "", owner: "x" },
      ],
      tasks: [
        { id: "contract", objective: "types" },
        { id: "impl", objective: "service", consumes: ["api"] },
      ],
    });
    expect(plan!.contracts).toEqual([
      { id: "api", paths: ["src/types.ts"], frozen: false, consumers: [], owner: "contract", version: "v1" },
    ]);
    expect(plan!.tasks[0].consumes).toBeUndefined();
    expect(plan!.tasks[1].consumes).toEqual(["api"]);
  });
});
