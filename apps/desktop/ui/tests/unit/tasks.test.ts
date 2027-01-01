import { describe, expect, test } from "nsh/test";
import { defaultGroupExpanded, groupTasks, groupUnifiedTasksByProject, mergeUnifiedTasks } from "../../src/lib/tasks";
import type { MissionSummary, RunRow } from "../../src/types";

function run(overrides: Partial<RunRow>): RunRow {
  return {
    id: "r",
    projectId: "p1",
    project: "Forge",
    request: "request",
    status: "completed",
    strategy: "focused",
    createdAt: 100,
    updatedAt: 100,
    ...overrides,
  } as RunRow;
}

describe("groupTasks", () => {
  test("groups runs by threadId and keeps the latest status and project", () => {
    const runs = [
      run({ id: "r1", threadId: "t1", request: "first", status: "failed", createdAt: 100, updatedAt: 110, projectId: "old", project: "Old" }),
      run({ id: "r2", threadId: "t1", request: "second", status: "completed", createdAt: 300, updatedAt: 320, projectId: "new", project: "New" }),
      run({ id: "r3", threadId: "t1", request: "third", status: "executing", createdAt: 200, updatedAt: 210 }),
    ];
    const tasks = groupTasks(runs);
    expect(tasks).toHaveLength(1);
    const task = tasks[0];
    expect(task.id).toBe("t1");
    expect(task.title).toBe("first");
    expect(task.status).toBe("completed");
    expect(task.projectId).toBe("new");
    expect(task.project).toBe("New");
    expect(task.createdAt).toBe(100);
    expect(task.updatedAt).toBe(320);
    expect(task.runIds).toEqual(["r1", "r3", "r2"]);
    expect(task.latestRunId).toBe("r2");
    expect(task.runCount).toBe(3);
  });

  test("threadless runs become single-run tasks keyed by run id", () => {
    const tasks = groupTasks([run({ id: "solo" }), run({ id: "nothread", threadId: "" })]);
    expect(tasks.map((t) => t.id).sort()).toEqual(["nothread", "solo"]);
    expect(tasks.find((t) => t.id === "solo")?.runCount).toBe(1);
    expect(tasks.find((t) => t.id === "solo")?.latestRunId).toBe("solo");
  });

  test("tasks are ordered by latest update and fall back to createdAt when updatedAt is 0", () => {
    const tasks = groupTasks([
      run({ id: "a", threadId: "ta", createdAt: 100, updatedAt: 0 }),
      run({ id: "b", threadId: "tb", createdAt: 50, updatedAt: 500 }),
      run({ id: "c", threadId: "tc", createdAt: 200, updatedAt: 250 }),
    ]);
    expect(tasks.map((t) => t.id)).toEqual(["tb", "tc", "ta"]);
    expect(tasks.find((t) => t.id === "ta")?.updatedAt).toBe(100);
  });

  test("does not mutate the input array and handles an empty list", () => {
    const runs = [run({ id: "r2", threadId: "t", createdAt: 20 }), run({ id: "r1", threadId: "t", createdAt: 10 })];
    const snapshot = runs.map((r) => r.id);
    groupTasks(runs);
    expect(runs.map((r) => r.id)).toEqual(snapshot);
    expect(groupTasks([])).toEqual([]);
  });
});

describe("groupUnifiedTasksByProject", () => {
  const task = (id: string, projectId: string, updatedAt: number, status = "completed", project = "") => ({
    id, kind: "chat" as const, title: id, projectId, project, status, updatedAt,
  });

  test("groups by project with the current project first, then recent activity, newest task first", () => {
    const groups = groupUnifiedTasksByProject(
      [
        task("a1", "p1", 100),
        task("b1", "p2", 500),
        task("a2", "p1", 300),
        task("c1", "p3", 400),
      ],
      [{ id: "p1", name: "Forge" }, { id: "p2", name: "Other" }, { id: "p3", name: "Third" }],
      "p1",
    );
    expect(groups.map((g) => g.projectId)).toEqual(["p1", "p2", "p3"]);
    expect(groups[0].isCurrent).toBe(true);
    expect(groups[0].name).toBe("Forge");
    expect(groups[0].tasks.map((t) => t.id)).toEqual(["a2", "a1"]);
    expect(groups[0].latestAt).toBe(300);
    expect(groups[1].isCurrent).toBe(false);
    expect(groups[1].latestAt).toBe(500);
  });

  test("falls back to the task project name and flags active work", () => {
    const groups = groupUnifiedTasksByProject(
      [task("x", "missing", 10, "completed", "Fallback"), task("y", "p2", 20, "executing", "")],
      [{ id: "p2", name: "Other" }],
      "p1",
    );
    expect(groups.find((g) => g.projectId === "missing")?.name).toBe("Fallback");
    expect(groups.find((g) => g.projectId === "p2")?.hasActive).toBe(true);
    expect(groups.find((g) => g.projectId === "missing")?.hasActive).toBe(false);
  });

  test("expands the current and active groups by default, all when searching or without a current project", () => {
    const groups = groupUnifiedTasksByProject(
      [task("a", "p1", 10), task("b", "p2", 20, "running"), task("c", "p3", 30)],
      [{ id: "p1", name: "One" }, { id: "p2", name: "Two" }, { id: "p3", name: "Three" }],
      "p1",
    );
    const current = groups.find((g) => g.projectId === "p1")!;
    const active = groups.find((g) => g.projectId === "p2")!;
    const idle = groups.find((g) => g.projectId === "p3")!;
    expect(defaultGroupExpanded(current, true, false)).toBe(true);
    expect(defaultGroupExpanded(active, true, false)).toBe(true);
    expect(defaultGroupExpanded(idle, true, false)).toBe(false);
    expect(defaultGroupExpanded(idle, true, true)).toBe(true);
    expect(defaultGroupExpanded(idle, false, false)).toBe(true);
  });
});


describe("mergeUnifiedTasks", () => {
  test("a recovered delegation stays on its thread and an earlier run cannot shadow a follow-up", () => {
    const parent = run({ id: "r1", threadId: "t1", request: "Original goal", status: "interrupted" });
    const child: MissionSummary = {
      id: "team1", threadId: "t1", runId: "r1", projectId: "p1", title: "Implementation",
      objective: "Subtasks", pipeline: "quick", autonomy: 1, status: "running", attention: "approval",
      priority: 0, createdAt: 100, updatedAt: 500, pauseReason: null, finishedAt: null,
    };
    const active = mergeUnifiedTasks(groupTasks([parent]), [child]);
    expect(active.length).toBe(1);
    expect(active[0].id).toBe("t1");
    expect(active[0].title).toBe("Original goal");
    expect(active[0].status).toBe("running");
    expect(active[0].mission?.attention).toBe("approval");
    expect(active[0].updatedAt).toBe(500);
    const reply = run({ id: "r2", threadId: "t1", createdAt: 300, updatedAt: 400 });
    const later = mergeUnifiedTasks(groupTasks([parent, reply]), [child]);
    expect(later.length).toBe(1);
    expect(later[0].status).toBe("completed");
    expect(later[0].mission).toBeUndefined();
    expect(later[0].updatedAt).toBe(400);
    expect(mergeUnifiedTasks(groupTasks([parent]), [{ ...child, projectId: "other" }])[0].mission).toBeUndefined();
  });

  test("merges chat tasks and missions ordered by updatedAt", () => {
    const chat = groupTasks([run({ id: "r1", threadId: "t1", request: "chat task", updatedAt: 200 })]);
    const missions: MissionSummary[] = [
      {
        id: "m1",
        projectId: "p1",
        title: "mission task",
        objective: "obj",
        pipeline: "standard",
        autonomy: 1,
        status: "running",
        pauseReason: null,
        priority: 0,
        createdAt: 100,
        updatedAt: 300,
        finishedAt: null,
      },
    ];
    const merged = mergeUnifiedTasks(chat, missions);
    expect(merged.map((t) => `${t.kind}:${t.id}`)).toEqual(["mission:m1", "chat:t1"]);
    expect(merged[0].mission?.pipeline).toBe("standard");
    expect(merged[1].chat?.runCount).toBe(1);
  });
});
