import { describe, expect, test } from "nsh/test";
import { setLocale } from "../../src/i18n";
import type { RunRow } from "../../src/types";
import type { AgentLane, RoleInfo } from "../../src/types/agentTeam";
import { agentDomId } from "../../src/lib/agentLanes";
import { createForgeMock, openForge, textIncludes, waitText, type ForgeMock, type MockRoutes } from "../support/forgeMock";

async function delayMs(app: { waitUntil: (cond: () => boolean, opts?: { timeout?: number }) => Promise<void> }, ms: number): Promise<void> {
  const until = Date.now() + ms;
  await app.waitUntil(() => Date.now() >= until, { timeout: ms + 2000 });
}

const P1 = { id: "proj-lanes-1", name: "lane-project", root: "/tmp/lane-project", createdAt: 1, updatedAt: 20 };

const BUILTIN_ROLES: RoleInfo[] = [
  makeRole({ id: "builtin:researcher", alias: "researcher", name: "Researcher", builtin: true, roleWrite: "readOnly", outputKind: "report" }),
  makeRole({ id: "builtin:engineering-manager", alias: "engineering-manager", name: "Engineering Manager", builtin: true, roleWrite: "taskScope", outputKind: "triage" }),
  makeRole({ id: "builtin:executor", alias: "executor", name: "Executor", builtin: true, roleWrite: "taskScope", outputKind: "patch" }),
  makeRole({ id: "builtin:planner", alias: "planner", name: "Planner", builtin: true, roleWrite: "readOnly", outputKind: "spec" }),
  makeRole({ id: "builtin:reviewer", alias: "reviewer", name: "Reviewer", builtin: true, roleWrite: "readOnly", outputKind: "review" }),
  makeRole({ id: "builtin:verifier", alias: "verifier", name: "Verifier", builtin: true, roleWrite: "workspace", outputKind: "patch" }),
  makeRole({ id: "builtin:architect", alias: "architect", name: "Architect", builtin: true, roleWrite: "readOnly", outputKind: "spec" }),
  makeRole({ id: "builtin:scribe", alias: "scribe", name: "Scribe", builtin: true, roleWrite: "readOnly", outputKind: "report" }),
];

const CUSTOM_ROLE = makeRole({
  id: "custom:perf-reviewer",
  alias: "perf-reviewer",
  name: "Perf Reviewer",
  builtin: false,
  instructions: "Review performance budgets.",
  roleWrite: "readOnly",
  outputKind: "review",
});

const ALL_ROLES = [...BUILTIN_ROLES, CUSTOM_ROLE];

function makeRole(overrides: Partial<RoleInfo> & Pick<RoleInfo, "id" | "alias" | "name">): RoleInfo {
  return {
    description: "Role description for " + overrides.name,
    role: null,
    avatar: null,
    instructions: "You are " + overrides.name + ".",
    model: null,
    thinkingLevel: "medium",
    skills: [],
    tools: [],
    roleWrite: null,
    outputKind: null,
    canDelegate: false,
    builtin: false,
    revision: 1,
    archived: false,
    ...overrides,
  };
}

function laneFor(projectId: string, agentId: string, threadId: string): AgentLane {
  return {
    id: "lane-" + agentDomId(agentId),
    projectId,
    agentId,
    title: "Lane " + agentId,
    threadId,
    createdAt: 1,
    updatedAt: 2,
  };
}

function runRow(id: string, threadId: string, request: string) {
  return {
    id,
    threadId,
    projectId: P1.id,
    project: P1.name,
    request,
    status: "completed",
    strategy: "focused",
    createdAt: 100,
    updatedAt: 200,
  };
}

function runDetail(runId: string, threadId: string, request: string, transcript: string) {
  return {
    run: {
      id: runId,
      projectId: P1.id,
      request,
      status: "completed",
      strategy: "focused",
      createdAt: 100,
      updatedAt: 200,
      threadId,
      transcriptError: null,
      model: "magpie / flash",
    },
    events: [],
    report: null,
    toolCalls: [],
    files: [],
    verification: [],
    plan: null,
    attachments: [],
    transcript,
    segments: [],
    threadId,
    usage: null,
    contextUsage: null,
    model: "magpie / flash",
    skills: [],
  };
}

function baseMock(options: { roles?: RoleInfo[]; runs?: RunRow[]; language?: string; routes?: MockRoutes } = {}): ForgeMock {
  const roles = options.roles ?? ALL_ROLES;
  return createForgeMock({
    bootstrap: {
      projects: [P1],
      runs: options.runs ?? [],
      settings: { projectId: P1.id, ...(options.language ? { language: options.language } : {}) },
    },
    routes: {
      "/agents": { agents: roles },
      "/agents/detail": (body) => {
        const found = roles.find((r) => r.id === body.id) ?? roles[0];
        return { agent: found };
      },
      "/agent-lanes/list": () => ({ lanes: [] }),
      "/agent-lanes/open": (body) => ({
        lane: laneFor(body.projectId, body.agentId, "agent-dm-" + body.agentId.split(":").pop()),
      }),
      ...options.routes,
    },
  });
}

describe("Agent team sidebar lanes and role editor", () => {
  test("M1-22 sidebar lists roles and clicking rows opens independent lane chat without generic selectors", async () => {
    const mock = baseMock();
    const app = await openForge(mock);
    await app.waitFor("id:agent-lanes-section", { timeout: 3000 });

    for (const role of BUILTIN_ROLES) {
      await app.waitFor("id:agent-lane-item-" + agentDomId(role.id), { timeout: 2000 });
    }
    await app.waitFor("id:agent-lane-item-" + agentDomId(CUSTOM_ROLE.id), { timeout: 2000 });
    // Positive control: normal chat exposes generic agent presets through the more-options menu.
    await app.press("id:composer-more-options");
    await app.waitFor("id:agent-option-auto", { timeout: 2000 });
    expect(app.shows("id:agent-option-auto")).toBe(true);
    await app.keyboard.press("escape");
    await app.waitUntil(() => !app.shows("id:agent-option-auto"), { timeout: 2000 });
    expect(textIncludes(app, "Researcher")).toBe(true);
    expect(textIncludes(app, "Engineering Manager")).toBe(true);
    expect(textIncludes(app, "Perf Reviewer")).toBe(true);

    await app.press("id:agent-lane-item-builtin_researcher");
    await app.waitFor("id:agent-lane-chat-header", { timeout: 3000 });
    expect(app.shows("id:agent-lane-chat-header")).toBe(true);
    expect(app.shows("id:agent-lane-fixed-role")).toBe(true);
    expect(textIncludes(app, "Researcher")).toBe(true);

    const openCall = mock.last("/agent-lanes/open");
    expect(openCall?.body.projectId).toBe(P1.id);
    expect(openCall?.body.agentId).toBe("builtin:researcher");

    // Fixed role lane hides generic agent dropdown options and ExecutionChoice controls.
    expect(app.shows("id:agent-option-auto")).toBe(false);
    expect(app.shows("id:agent-option-" + CUSTOM_ROLE.id)).toBe(false);
    expect(app.shows("id:agent-option-perf-reviewer")).toBe(false);
    expect(app.shows("id:execution-auto")).toBe(false);
    expect(app.shows("id:execution-team")).toBe(false);

    // With more-options menu actually opened inside lane, generic agent preset rows stay absent.
    await app.press("id:composer-more-options");
    await delayMs(app, 350);
    expect(app.shows("id:agent-option-auto")).toBe(false);
    expect(app.shows("id:agent-option-perf-reviewer")).toBe(false);
    expect(app.shows("id:composer-agent-fixed")).toBe(true);
    await app.keyboard.press("escape");
    await delayMs(app, 200);

    await app.press("id:agent-lane-item-" + agentDomId("builtin:engineering-manager"));
    await app.waitUntil(
      () => mock.last("/agent-lanes/open")?.body.agentId === "builtin:engineering-manager" && textIncludes(app, "Engineering Manager"),
      { timeout: 3000 },
    );
    expect(mock.last("/agent-lanes/open")?.body.projectId).toBe(P1.id);
    expect(app.shows("id:agent-option-auto")).toBe(false);
    expect(app.shows("id:execution-auto")).toBe(false);
  });

  test("M1-23 lane histories stay independent and follow-up sends bind to active lane threadId", async () => {
    const researcher = BUILTIN_ROLES[0];
    const em = BUILTIN_ROLES[1];
    const lanes: AgentLane[] = [
      laneFor(P1.id, researcher.id, "thread-lane-A"),
      laneFor(P1.id, em.id, "thread-lane-B"),
    ];
    const runs = [
      runRow("run-lane-a", "thread-lane-A", "alpha task"),
      runRow("run-lane-b", "thread-lane-B", "beta task"),
    ];
    const mock = baseMock({
      runs,
      routes: {
        "/agent-lanes/list": () => ({ lanes }),
        "/agent-lanes/open": (body) => ({
          lane: body.agentId === researcher.id ? lanes[0] : lanes[1],
        }),
        "/events": (body) => {
          const key = body.run_id;
          const isB = key === "run-lane-b" || key === "thread-lane-B";
          return isB
            ? runDetail("run-lane-b", "thread-lane-B", "beta task", "BETA_LANE_MSG")
            : runDetail("run-lane-a", "thread-lane-A", "alpha task", "ALPHA_LANE_MSG");
        },
        "/run": (body) => ({
          runId: "run-new-a",
          threadId: body.threadId ?? "thread-lane-A",
          sessionId: "session-" + (body.threadId ?? "thread-lane-A"),
        }),
        "/live": { runs: {} },
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:agent-lane-item-builtin_researcher", { timeout: 3000 });

    await app.press("id:agent-lane-item-builtin_researcher");
    await waitText(app, "ALPHA_LANE_MSG");
    expect(textIncludes(app, "BETA_LANE_MSG")).toBe(false);

    await app.type("id:composer-input", "Follow up in lane A");
    await app.press("id:send-button");
    await app.waitUntil(() => mock.count("/run") >= 1, { timeout: 3000 });
    expect(mock.last("/run")?.body.threadId).toBe("thread-lane-A");
    expect(mock.last("/run")?.body.threadId).not.toBe("thread-lane-B");

    await app.press("id:agent-lane-item-" + agentDomId("builtin:engineering-manager"));
    await waitText(app, "BETA_LANE_MSG");
    expect(textIncludes(app, "ALPHA_LANE_MSG")).toBe(false);

    await app.press("id:agent-lane-item-builtin_researcher");
    await waitText(app, "ALPHA_LANE_MSG");
    expect(textIncludes(app, "BETA_LANE_MSG")).toBe(false);
  });

  test("M1-24 role editor validates empty fields, saves selected policies, and refreshes agents", async () => {
    let savedRole: RoleInfo | null = null;
    const mock = baseMock({
      routes: {
        "/agents/save": (body) => {
          const agent = makeRole({
            id: body.id ?? "custom:saved-perf",
            alias: "saved-perf",
            name: body.name,
            instructions: body.instructions,
            description: body.description ?? "",
            roleWrite: body.roleWrite ?? null,
            outputKind: body.outputKind ?? null,
            thinkingLevel: body.thinkingLevel ?? null,
            builtin: false,
          });
          savedRole = agent;
          return { agent };
        },
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:agent-lane-new-role", { timeout: 3000 });
    const agentsCallsBefore = mock.count("/agents");

    await app.press("id:agent-lane-new-role");
    await app.waitFor("id:role-editor-dialog", { timeout: 2000 });
    await app.press("id:role-editor-save");
    await app.waitFor("id:role-editor-error", { timeout: 2000 });
    expect(mock.count("/agents/save")).toBe(0);
    expect(app.shows("id:role-editor-error")).toBe(true);

    await app.type("id:role-editor-name", "Custom Perf Reviewer");
    await app.type("id:role-editor-instructions", "You review performance budgets.");
    await app.press("id:role-editor-write-readOnly");
    await app.press("id:role-editor-output-report");
    await app.press("id:role-editor-thinking-high");

    await app.press("id:role-editor-save");
    await app.waitUntil(() => mock.count("/agents/save") === 1 && !app.shows("id:role-editor-dialog"), { timeout: 3000 });

    const body = mock.last("/agents/save")!.body;
    expect(body.name).toBe("Custom Perf Reviewer");
    expect(body.instructions).toBe("You review performance budgets.");
    expect(body.roleWrite).toBe("readOnly");
    expect(body.outputKind).toBe("report");
    expect(body.thinkingLevel).toBe("high");
    expect(savedRole).not.toBeNull();
    await app.waitUntil(() => mock.count("/agents") > agentsCallsBefore, { timeout: 2000 });
  });

  test("M1-25 role editor double-submit protection sends at most one save request", async () => {
    let calls = 0;
    const mock = baseMock({
      routes: {
        "/agents/save": async (body) => {
          calls += 1;
          let resolve!: () => void;
          const promise = new Promise<void>((r) => { resolve = r; });
          setTimeout(resolve, 150);
          await promise;
          return {
            agent: makeRole({
              id: "custom:double-submit",
              alias: "double-submit",
              name: body.name,
              instructions: body.instructions,
            }),
          };
        },
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:agent-lane-new-role", { timeout: 3000 });
    await app.press("id:agent-lane-new-role");
    await app.waitFor("id:role-editor-dialog", { timeout: 2000 });

    await app.type("id:role-editor-name", "Double Submit Role");
    await app.type("id:role-editor-instructions", "Only save once.");
    const p1 = app.press("id:role-editor-save");
    const p2 = app.press("id:role-editor-save");
    await Promise.allSettled([p1, p2]);

    await app.waitUntil(() => mock.count("/agents/save") >= 1, { timeout: 2000 });
    const until = Date.now() + 400;
    await app.waitUntil(() => Date.now() >= until, { timeout: 2000 });
    expect(calls).toBe(1);
    expect(mock.count("/agents/save")).toBe(1);
    await app.waitUntil(() => !app.shows("id:role-editor-dialog"), { timeout: 2000 });
  });

  test("M1-26 mid-save failure preserves dialog and draft then retry succeeds", async () => {
    let failSave = true;
    const mock = baseMock({
      routes: {
        "/agents/detail": () => ({ agent: CUSTOM_ROLE }),
        "/agents/save": (body) => {
          if (failSave) throw new Error("revision conflict");
          return {
            agent: makeRole({
              id: CUSTOM_ROLE.id,
              alias: CUSTOM_ROLE.alias,
              name: body.name,
              instructions: body.instructions,
              revision: CUSTOM_ROLE.revision + 1,
            }),
          };
        },
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:agent-lane-edit-" + agentDomId(CUSTOM_ROLE.id), { timeout: 3000 });
    await app.press("id:agent-lane-edit-" + agentDomId(CUSTOM_ROLE.id));
    await app.waitFor("id:role-editor-dialog", { timeout: 2000 });
    await app.waitUntil(() => (app.value("id:role-editor-instructions") ?? "").length > 0, { timeout: 2000 });

    await app.type("id:role-editor-instructions", " NEW_DRAFT_MARKER");
    await app.waitUntil(() => (app.value("id:role-editor-instructions") ?? "").includes("NEW_DRAFT_MARKER"), { timeout: 2000 });
    const agentsCallsBefore = mock.count("/agents");

    await app.press("id:role-editor-save");
    await app.waitUntil(() => mock.count("/agents/save") === 1, { timeout: 2000 });
    await app.waitUntil(() => app.shows("id:role-editor-error") || textIncludes(app, "revision conflict"), { timeout: 2000 });
    expect(app.shows("id:role-editor-dialog")).toBe(true);
    expect((app.value("id:role-editor-instructions") ?? "").includes("NEW_DRAFT_MARKER")).toBe(true);

    failSave = false;
    await app.press("id:role-editor-save");
    await app.waitUntil(() => mock.count("/agents/save") === 2 && !app.shows("id:role-editor-dialog"), { timeout: 3000 });
    await app.waitUntil(() => mock.count("/agents") > agentsCallsBefore, { timeout: 2000 });
  });

  test("M1-27 builtin role duplicates without archive while custom role archives with confirmation-free call", async () => {
    const duplicateRole = makeRole({
      id: "custom:researcher-copy",
      alias: "researcher-copy",
      name: "Researcher Copy",
      builtin: false,
    });
    const mock = baseMock({
      routes: {
        "/agents/detail": (body) => ({
          agent: [...ALL_ROLES, duplicateRole].find((r) => r.id === body.id) ?? BUILTIN_ROLES[0],
        }),
        "/agents/duplicate": () => ({ agent: duplicateRole }),
        "/agents/archive": () => ({ ok: true as const }),
      },
    });
    const app = await openForge(mock);

    await app.waitFor("id:agent-lane-edit-builtin_researcher", { timeout: 3000 });
    await app.press("id:agent-lane-edit-builtin_researcher");
    await app.waitFor("id:role-editor-dialog", { timeout: 2000 });
    expect(app.shows("id:role-editor-archive")).toBe(false);
    expect(app.shows("id:role-editor-duplicate")).toBe(true);

    const agentsBeforeDuplicate = mock.count("/agents");
    await app.press("id:role-editor-duplicate");
    await app.waitUntil(() => mock.count("/agents/duplicate") === 1, { timeout: 2000 });
    expect(mock.last("/agents/duplicate")?.body.id).toBe("builtin:researcher");
    await app.waitUntil(() => mock.count("/agents") > agentsBeforeDuplicate, { timeout: 2000 });
    if (app.shows("id:role-editor-dialog")) {
      await app.press("id:role-editor-close");
      await app.waitUntil(() => !app.shows("id:role-editor-dialog"), { timeout: 2000 });
    }

    await app.waitFor("id:agent-lane-edit-" + agentDomId(CUSTOM_ROLE.id), { timeout: 2000 });
    await app.press("id:agent-lane-edit-" + agentDomId(CUSTOM_ROLE.id));
    await app.waitFor("id:role-editor-dialog", { timeout: 2000 });
    expect(app.shows("id:role-editor-archive")).toBe(true);

    const agentsBeforeArchive = mock.count("/agents");
    await app.press("id:role-editor-archive");
    await app.waitUntil(() => mock.count("/agents/archive") === 1 && !app.shows("id:role-editor-dialog"), { timeout: 3000 });
    expect(mock.last("/agents/archive")?.body).toEqual({ id: CUSTOM_ROLE.id });
    await app.waitUntil(() => mock.count("/agents") > agentsBeforeArchive, { timeout: 2000 });
  });

  test("M1-28 English locale sidebar and role editor render no CJK text or leaked i18n keys", async () => {
    setLocale("zh");
    try {
      const mock = baseMock({
        roles: ALL_ROLES.map((r) => ({ ...r, description: "English description", instructions: "English instructions" })),
        language: "en",
      });
      const app = await openForge(mock, { platform: "macos" });
      await app.waitFor("id:agent-lanes-section", { timeout: 3000 });
      await app.press("id:agent-lane-new-role");
      await app.waitFor("id:role-editor-dialog", { timeout: 2000 });

      const cjk: string[] = [];
      const leakedKeys: string[] = [];
      for (const raw of app.texts()) {
        const text = raw.trim();
        if (!text) continue;
        if (/[\u4e00-\u9fff]/.test(text) && text !== "简体中文") cjk.push(text);
        if (text.includes("agentLanes.") || text.includes("settings.role")) leakedKeys.push(text);
      }
      expect(cjk.join(" | ")).toBe("");
      expect(leakedKeys.join(" | ")).toBe("");
    } finally {
      setLocale("zh");
    }
  });
});
