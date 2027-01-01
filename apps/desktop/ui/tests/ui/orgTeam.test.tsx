import { describe, expect, test, type App } from "nsh/test";
import { setLocale } from "../../src/i18n";
import { zh } from "../../src/i18n/locales/zh";
import { agentDomId } from "../../src/lib/agentLanes";
import type { AgentInfo } from "../../src/types";
import type { OrgSlotInfo, OrgTeamInfo, OrgTeamSummary } from "../../src/types/orgTeam";
import { createForgeMock, openForge, textIncludes, waitText, type ForgeMock } from "../support/forgeMock";

const P1 = { id: "proj-m2-1", name: "org-demo", root: "/tmp/org-demo", createdAt: 1, updatedAt: 2 };

const ROLE_SEEDS: [string, string][] = [
  ["builtin:researcher", "Researcher"],
  ["builtin:engineering-manager", "Engineering Manager"],
  ["builtin:backlog", "Backlog"],
  ["builtin:research", "Research"],
  ["builtin:formalizer", "Formalizer"],
  ["builtin:executor", "Executor"],
  ["builtin:perf-demon", "Perf Demon"],
  ["builtin:lander", "Lander"],
];

const AGENTS: AgentInfo[] = ROLE_SEEDS.map(([id, name]) => ({
  id,
  alias: id,
  name,
  description: "Built-in role " + name,
  instructions: "Perform the " + name + " role.",
  skills: [],
  tools: [],
  builtin: true,
  revision: 1,
}));

function slotInfo(
  slotId: string,
  agentId: string,
  parentSlot: string | null,
  responsibility: string,
  maxSwarm: number,
): OrgSlotInfo {
  const agentName = AGENTS.find((a) => a.id === agentId)?.name ?? "Executor";
  return {
    slotId,
    agentId,
    parentSlot,
    responsibility,
    required: true,
    maxSwarm,
    overrides: null,
    agentName,
  };
}

const BUILTIN_SLOT_IDS = [
  "researcher",
  "engineering-manager",
  "backlog",
  "research",
  "formalizer",
  "executor",
  "perf-demon",
  "lander",
] as const;

const BUILTIN_TEAM: OrgTeamInfo = {
  id: "builtin:engineering-org",
  name: "Engineering Org",
  description: "Default engineering organization",
  revision: 1,
  builtin: true,
  archived: false,
  approverTitle: "Lauren",
  coordination: "hierarchy",
  maxActiveAgents: 6,
  allowTemporaryAgents: true,
  slots: [
    slotInfo("researcher", "builtin:researcher", null, "Research requirements", 2),
    slotInfo("engineering-manager", "builtin:engineering-manager", null, "Coordinate delivery", 2),
    slotInfo("backlog", "builtin:backlog", "researcher", "Maintain backlog", 2),
    slotInfo("research", "builtin:research", "researcher", "Investigate options", 2),
    slotInfo("formalizer", "builtin:formalizer", "researcher", "Formalize specs", 2),
    slotInfo("executor", "builtin:executor", "engineering-manager", "Execute tasks", 3),
    slotInfo("perf-demon", "builtin:perf-demon", "engineering-manager", "Optimize performance", 2),
    slotInfo("lander", "builtin:lander", "engineering-manager", "Land pull requests", 1),
  ],
  edges: [
    { fromSlot: "engineering-manager", toSlot: "researcher", kind: "chat" },
    { fromSlot: "researcher", toSlot: "engineering-manager", kind: "reviewPr" },
    { fromSlot: "lander", toSlot: "main", kind: "land" },
  ],
};

const CUSTOM_TEAM: OrgTeamInfo = {
  id: "custom:org-1",
  name: "Custom Delivery Org",
  description: "Custom delivery team",
  revision: 1,
  builtin: false,
  archived: false,
  approverTitle: "Casey",
  coordination: "hierarchy",
  maxActiveAgents: 4,
  allowTemporaryAgents: true,
  slots: [
    slotInfo("custom-lead", "builtin:engineering-manager", null, "Lead delivery", 2),
    slotInfo("custom-builder", "builtin:executor", "custom-lead", "Build features", 2),
    slotInfo("custom-reviewer", "builtin:researcher", "custom-lead", "Review changes", 1),
  ],
  edges: [
    { fromSlot: "custom-lead", toSlot: "custom-builder", kind: "report" },
    { fromSlot: "custom-lead", toSlot: "custom-reviewer", kind: "chat" },
  ],
};

function toSummary(team: OrgTeamInfo): OrgTeamSummary {
  return {
    id: team.id,
    name: team.name,
    description: team.description,
    activeRevision: team.revision,
    builtin: team.builtin,
    memberCount: team.slots.length,
    updatedAt: team.revision,
  };
}

function setupOrgMock(options: { language?: string } = {}) {
  const state = { failSave: false };
  const teamsById = new Map<string, OrgTeamInfo>([
    [BUILTIN_TEAM.id, BUILTIN_TEAM],
    [CUSTOM_TEAM.id, CUSTOM_TEAM],
  ]);
  const archivedIds = new Set<string>();

  const listPayload = () => ({
    teams: [...teamsById.values()].filter((t) => !t.archived && !archivedIds.has(t.id)).map(toSummary),
  });

  const mock = createForgeMock({
    bootstrap: {
      projects: [P1],
      runs: [],
      missions: [],
      settings: { projectId: P1.id, language: options.language ?? "zh" },
    },
    routes: {
      "/agents": { agents: AGENTS },
      "/agent-lanes/list": { lanes: [] },
      "/teams/list": () => listPayload(),
      "/teams/detail": (body) => {
        const team = teamsById.get(body.id);
        if (!team) throw new Error("Unknown team: " + body.id);
        return { team };
      },
      "/teams/save": (body) => {
        if (state.failSave) throw new Error("backend cycle check rejected");
        const prev = (body.id ? teamsById.get(body.id) : undefined) ?? CUSTOM_TEAM;
        const next: OrgTeamInfo = {
          ...prev,
          id: body.id ?? "custom:saved-1",
          name: body.name,
          description: body.description ?? prev.description,
          approverTitle: body.approverTitle ?? null,
          coordination: body.coordination ?? prev.coordination,
          maxActiveAgents: body.maxActiveAgents ?? prev.maxActiveAgents,
          allowTemporaryAgents: body.allowTemporaryAgents ?? prev.allowTemporaryAgents,
          revision: prev.revision + 1,
          builtin: false,
          slots: body.slots.map((s) => ({
            slotId: s.slotId,
            agentId: s.agentId,
            parentSlot: s.parentSlot ?? null,
            responsibility: s.responsibility ?? null,
            required: s.required ?? true,
            maxSwarm: s.maxSwarm ?? null,
            overrides: s.overrides ?? null,
            agentName: AGENTS.find((a) => a.id === s.agentId)?.name ?? "Executor",
          })),
          edges: (body.edges ?? prev.edges).map((e) => ({ fromSlot: e.fromSlot, toSlot: e.toSlot, kind: e.kind })),
        };
        teamsById.set(next.id, next);
        return { team: next };
      },
      "/teams/duplicate": (body) => {
        const source = teamsById.get(body.id) ?? CUSTOM_TEAM;
        const copy: OrgTeamInfo = {
          ...source,
          id: "custom:copy-1",
          name: body.name ?? source.name + " Copy",
          builtin: false,
          revision: 1,
          slots: source.slots.map((s) => ({ ...s })),
          edges: source.edges.map((e) => ({ ...e })),
        };
        teamsById.set(copy.id, copy);
        return { team: copy };
      },
      "/teams/archive": (body) => {
        archivedIds.add(body.id);
        return { ok: true };
      },
      "/mission/create": (body) => ({
        mission: {
          id: "m-org-1",
          projectId: body.projectId || P1.id,
          parentId: null,
          forkSeq: null,
          title: body.title ?? "Team org run",
          objective: body.objective,
          pipeline: body.pipeline ?? "team",
          autonomy: body.autonomy ?? 1,
          status: "running",
          pauseReason: null,
          priority: 0,
          policy: { ...(body.policy ?? {}) } as Record<string, unknown>,
          budget: { ...(body.budget ?? {}) },
          playbookId: null,
          triggerId: null,
          stages: [],
          tasks: [],
          attempts: [],
          gates: [],
          inbox: [],
          createdAt: 1,
          updatedAt: 2,
          finishedAt: null,
          lastSeq: 0,
          eventCount: 0,
        },
      }),
      "/mission/detail": { changed: false, lastSeq: 0 },
    },
  });

  return { mock, state };
}

async function openTeamPage(mock: ForgeMock): Promise<App> {
  const app = await openForge(mock, { platform: "macos" });
  await app.waitFor("id:nav-team", { timeout: 5000 });
  await app.press("id:nav-team");
  await app.waitFor("id:team-org-page", { timeout: 5000 });
  return app;
}

async function selectTemplate(app: App, team: OrgTeamInfo): Promise<void> {
  await app.press("id:team-template-item-" + agentDomId(team.id));
  await app.waitUntil(() => app.value("id:team-org-name-input") === team.name, { timeout: 5000 });
}

describe("M2 team organization page", () => {
  test("M2-23 team nav renders builtin org graph, slot inspector, and switches to custom template", async () => {
    const { mock } = setupOrgMock();
    const app = await openTeamPage(mock);
    await waitText(app, BUILTIN_TEAM.name);

    expect(app.shows("id:team-org-page")).toBe(true);
    expect(app.shows("id:org-approver-node")).toBe(true);
    expect(textIncludes(app, "Lauren")).toBe(true);
    for (const slotId of BUILTIN_SLOT_IDS) {
      expect(app.shows("id:org-slot-node-" + agentDomId(slotId))).toBe(true);
    }
    // Builtin protection: archive button is absent for builtin template.
    expect(app.shows("id:team-org-archive")).toBe(false);

    await app.press("id:org-slot-node-" + agentDomId("executor"));
    await app.waitFor("id:org-slot-inspector", { timeout: 3000 });
    expect(app.shows("id:org-slot-inspector")).toBe(true);
    expect(textIncludes(app, "Executor")).toBe(true);

    // Switch to custom template: custom-only node appears, builtin-only node disappears.
    await app.press("id:team-template-item-" + agentDomId(CUSTOM_TEAM.id));
    await app.waitFor("id:org-slot-node-" + agentDomId("custom-lead"), { timeout: 5000 });
    expect(app.shows("id:org-slot-node-" + agentDomId("custom-lead"))).toBe(true);
    expect(app.shows("id:org-slot-node-" + agentDomId("researcher"))).toBe(false);
    expect(app.shows("id:team-org-archive")).toBe(true);
  });

  test("M2-23 english locale team page renders without Chinese or leaked i18n keys", async () => {
    setLocale("zh");
    try {
      const { mock } = setupOrgMock({ language: "en" });
      const app = await openTeamPage(mock);
      await app.waitFor("id:org-slot-node-" + agentDomId("executor"), { timeout: 5000 });
      await app.press("id:org-slot-node-" + agentDomId("executor"));
      await app.waitFor("id:org-slot-inspector", { timeout: 3000 });

      const keySet = new Set<string>(Object.keys(zh));
      const issues: string[] = [];
      for (const raw of app.texts()) {
        const text = raw.trim();
        if (!text) continue;
        if (/[\u4e00-\u9fff]/.test(text) && text !== "简体中文") issues.push("CJK:" + text.slice(0, 70));
        if (keySet.has(text) || text.split(" · ").some((part) => keySet.has(part.trim()))) {
          issues.push("KEY:" + text.slice(0, 60));
        }
      }
      expect(issues.join(" || ")).toBe("");
    } finally {
      setLocale("zh");
    }
  });

  test("M2-24 custom template edits save once with exact body fields and refresh list", async () => {
    const { mock } = setupOrgMock();
    const app = await openTeamPage(mock);
    await selectTemplate(app, CUSTOM_TEAM);
    await waitText(app, CUSTOM_TEAM.name);

    await app.press("id:org-slot-node-" + agentDomId("custom-builder"));
    await app.waitFor("id:org-slot-inspector", { timeout: 3000 });
    await app.waitUntil(() => app.value("id:org-slot-responsibility-input") === "Build features", { timeout: 3000 });

    const listCallsBefore = mock.count("/teams/list");

    await app.clear("id:team-org-name-input");
    await app.type("id:team-org-name-input", "Renamed Custom Org");

    await app.clear("id:org-slot-responsibility-input");
    await app.type("id:org-slot-responsibility-input", "RESP_EDITED_MARK_9");

    await app.clear("id:org-slot-max-swarm-input");
    await app.type("id:org-slot-max-swarm-input", "4");

    await app.clear("id:team-org-approver-input");
    await app.type("id:team-org-approver-input", "Boss Approval");

    await app.press("id:team-org-save");
    await app.waitUntil(() => mock.count("/teams/save") === 1, { timeout: 5000 });
    await app.waitUntil(() => mock.count("/teams/list") > listCallsBefore, { timeout: 5000 });

    expect(mock.count("/teams/save")).toBe(1);
    expect(mock.count("/teams/list") > listCallsBefore).toBe(true);
    const body = mock.last("/teams/save")?.body;
    expect(body?.id).toBe("custom:org-1");
    expect(body?.name).toBe("Renamed Custom Org");
    expect(body?.approverTitle).toBe("Boss Approval");
    expect(Array.isArray(body?.edges)).toBe(true);
    const editedSlot = body?.slots.find((s) => s.slotId === "custom-builder");
    expect(editedSlot).toBeTruthy();
    expect(editedSlot?.responsibility).toBe("RESP_EDITED_MARK_9");
    expect(typeof editedSlot?.maxSwarm).toBe("number");
    expect(editedSlot?.maxSwarm).toBe(4);
  });

  test("M2-25 client validation blocks maxSwarm 0 and backend failure preserves draft until retry succeeds", async () => {
    const { mock, state } = setupOrgMock();
    const app = await openTeamPage(mock);
    await selectTemplate(app, CUSTOM_TEAM);

    await app.press("id:org-slot-node-" + agentDomId("custom-builder"));
    await app.waitFor("id:org-slot-inspector", { timeout: 3000 });
    await app.waitUntil(() => app.value("id:org-slot-responsibility-input") === "Build features", { timeout: 3000 });

    // ① maxSwarm = 0 blocked on client: zero requests, error shown.
    await app.clear("id:org-slot-max-swarm-input");
    await app.type("id:org-slot-max-swarm-input", "0");
    await app.press("id:team-org-save");
    await app.waitFor("id:team-org-error", { timeout: 3000 });
    expect(app.shows("id:team-org-error")).toBe(true);
    expect(mock.count("/teams/save")).toBe(0);

    // ② Fix maxSwarm, keep draft marker, simulate backend rejection.
    await app.clear("id:org-slot-max-swarm-input");
    await app.type("id:org-slot-max-swarm-input", "2");
    await app.clear("id:org-slot-responsibility-input");
    await app.type("id:org-slot-responsibility-input", "Build features DRAFT_KEEP_MARK_55");
    expect((app.value("id:org-slot-responsibility-input") ?? "").includes("DRAFT_KEEP_MARK_55")).toBe(true);

    state.failSave = true;
    await app.press("id:team-org-save");
    await app.waitUntil(() => mock.count("/teams/save") === 1 && app.shows("id:team-org-error"), { timeout: 5000 });
    expect(app.shows("id:team-org-page")).toBe(true);
    expect((app.value("id:org-slot-responsibility-input") ?? "").includes("DRAFT_KEEP_MARK_55")).toBe(true);

    // Retry succeeds and clears error.
    state.failSave = false;
    await app.press("id:team-org-save");
    await app.waitUntil(() => mock.count("/teams/save") === 2, { timeout: 5000 });
    await app.waitUntil(() => !app.shows("id:team-org-error"), { timeout: 5000 });
    expect(mock.count("/teams/save")).toBe(2);
    expect(app.shows("id:team-org-error")).toBe(false);
  });

  test("M2-26 add child slot, delete selected slot, duplicate and archive custom template", async () => {
    const { mock } = setupOrgMock();
    const app = await openTeamPage(mock);
    await selectTemplate(app, CUSTOM_TEAM);

    await app.press("id:org-slot-node-" + agentDomId("custom-lead"));
    await app.waitFor("id:org-slot-inspector", { timeout: 3000 });

    // Custom slots use custom-* ids, so smallest unused positive integer slot-N is slot-1.
    const newSlotId = "slot-1";
    const newNodeSelector = "id:org-slot-node-" + agentDomId(newSlotId);
    expect(app.shows(newNodeSelector)).toBe(false);

    await app.press("id:org-add-child-slot");
    await app.waitFor(newNodeSelector, { timeout: 3000 });
    expect(app.shows(newNodeSelector)).toBe(true);
    await app.waitUntil(() => app.value("id:org-slot-id-input") === newSlotId, { timeout: 3000 });
    expect(app.value("id:org-slot-id-input")).toBe(newSlotId);

    await app.press("id:org-slot-delete");
    await app.waitUntil(() => !app.shows(newNodeSelector), { timeout: 3000 });
    expect(app.shows(newNodeSelector)).toBe(false);
    for (const existingId of ["custom-lead", "custom-builder", "custom-reviewer"]) {
      expect(app.shows("id:org-slot-node-" + agentDomId(existingId))).toBe(true);
    }

    // Duplicate currently selected template and refresh team list.
    const listBeforeDuplicate = mock.count("/teams/list");
    await app.press("id:team-org-duplicate");
    await app.waitUntil(() => mock.count("/teams/duplicate") === 1, { timeout: 5000 });
    await app.waitUntil(() => mock.count("/teams/list") > listBeforeDuplicate, { timeout: 5000 });
    expect(mock.count("/teams/duplicate")).toBe(1);
    expect(mock.last("/teams/duplicate")?.body.id).toBe(CUSTOM_TEAM.id);
    expect(mock.count("/teams/list") > listBeforeDuplicate).toBe(true);

    // Builtin has no archive button; custom shows and invokes archive with non-builtin id.
    await selectTemplate(app, BUILTIN_TEAM);
    expect(app.shows("id:team-org-archive")).toBe(false);

    await selectTemplate(app, CUSTOM_TEAM);
    await app.waitFor("id:team-org-archive", { timeout: 3000 });
    expect(app.shows("id:team-org-archive")).toBe(true);
    const listBeforeArchive = mock.count("/teams/list");
    await app.press("id:team-org-archive");
    await app.waitUntil(() => mock.count("/teams/archive") === 1, { timeout: 5000 });
    await app.waitUntil(() => mock.count("/teams/list") > listBeforeArchive, { timeout: 5000 });

    const archiveBody = mock.last("/teams/archive")?.body;
    expect(archiveBody?.id).toBe(CUSTOM_TEAM.id);
    expect((archiveBody?.id ?? "").startsWith("builtin:")).toBe(false);
    expect(mock.count("/teams/list") > listBeforeArchive).toBe(true);
  });

  test("M2-27 run from team org requires objective and creates mission with teamTemplateId", async () => {
    const { mock } = setupOrgMock();
    const app = await openTeamPage(mock);
    await app.waitFor("id:org-slot-node-" + agentDomId("executor"), { timeout: 5000 });
    await app.waitUntil(() => app.value("id:team-org-name-input") === BUILTIN_TEAM.name, { timeout: 5000 });
    await app.waitFor("id:team-org-run", { timeout: 3000 });

    // Empty objective does not call /mission/create.
    await app.clear("id:team-org-run-objective");
    await app.press("id:team-org-run");
    expect(mock.count("/mission/create")).toBe(0);

    await app.clear("id:team-org-run-objective");
    await app.type("id:team-org-run-objective", "Ship M2 objective with team swarm");
    await app.press("id:team-org-run");

    await app.waitUntil(
      () => mock.count("/mission/create") === 1 && app.shows("id:team-org-active-run") && app.shows("id:team-org-open-mission"),
      { timeout: 5000 },
    );
    expect(mock.count("/mission/create")).toBe(1);
    expect(app.shows("id:team-org-active-run")).toBe(true);
    expect(app.shows("id:team-org-open-mission")).toBe(true);

    const body = mock.last("/mission/create")?.body;
    expect(body?.objective).toBe("Ship M2 objective with team swarm");
    const policy = body?.policy as unknown as Record<string, unknown> | undefined;
    expect(policy?.teamTemplateId).toBe(BUILTIN_TEAM.id);
  });
});
