import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

const PROJECT = {
  id: "proj-1",
  name: "Forge",
  root: "/tmp/forge-project",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

const PLAN = {
  objective: "Ship shared API",
  acceptanceCriteria: [{ id: "ac1", description: "API file exists" }],
  contracts: [{ id: "api", owner: "api", version: "v1", paths: ["src/types.ts"], frozen: false }],
  tasks: [
    {
      id: "api",
      objective: "Build API types",
      kind: "implement",
      dependsOn: [],
      skills: [],
      writeScope: ["src/types.ts"],
      resources: [],
      isolation: "shared",
      acceptanceIds: ["ac1"],
      agent: "nsh-engineer",
    },
  ],
};

describe("Team page plan preview", () => {
  test("shows agents, contracts and per-task verification controls after planning", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { projectId: "proj-1" } },
      routes: {
        "/team/plan": () => ({ runId: "plan-run", plan: PLAN }),
        "/project/tree": { files: [], truncated: false },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:nav-team");
    await waitText(app, "让团队拆分并并行完成任务");
    await app.type("id:team-composer-input", "Ship shared API");
    await app.press("id:team-send-button");
    await waitText(app, "执行计划");
    expect(mock.last("/team/plan")!.body.prompt).toBe("Ship shared API");
    expect(textIncludes(app, "nsh-engineer")).toBe(true);
    expect(textIncludes(app, "api · owner api · src/types.ts")).toBe(true);
    expect(textIncludes(app, "ac1: API file exists")).toBe(true);
    expect(textIncludes(app, "每任务合并前验证（shift-left）")).toBe(true);
    expect(app.shows("id:team-verify-nodes")).toBe(true);
    expect(app.shows("id:team-start")).toBe(true);
  });
});
