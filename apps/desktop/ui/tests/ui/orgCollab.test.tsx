import { describe, expect, test, type App } from "nsh/test";
import { setLocale } from "../../src/i18n";
import { zh } from "../../src/i18n/locales/zh";
import { agentDomId } from "../../src/lib/agentLanes";
import type { AgentInfo } from "../../src/types";
import type { DirectedNoteView, OrgLandingInfo, OrgSlotInfo, OrgTeamInfo, OrgTeamSummary } from "../../src/types/orgTeam";
import { createForgeMock, openForge, textIncludes, type ForgeMock } from "../support/forgeMock";

const MISSION_ID = "m-org-1";
const P1 = { id: "proj-m3-1", name: "m3-proj", root: "/tmp/m3-proj", createdAt: 1, updatedAt: 2 };

const DIRECTED_NOTES_ROUTE = "/mission/directed-notes" as Parameters<ForgeMock["count"]>[0];

type LimitInboxItem = { id: string; kind: string; status: string; payload: unknown };

const DEFAULT_LANDING: OrgLandingInfo = {
  mode: "workspaceFiles",
  approval: "auto",
  targetBranch: null,
  allowPush: false,
};

const AGENTS: AgentInfo[] = (
  [
    ["builtin:lander", "Lander"],
    ["builtin:executor", "Executor"],
    ["builtin:reviewer", "Reviewer"],
  ] as [string, string][]
).map(([id, name]) => ({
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
): OrgSlotInfo {
  const agentName = AGENTS.find((a) => a.id === agentId)?.name ?? "Executor";
  return {
    slotId,
    agentId,
    parentSlot,
    responsibility,
    required: true,
    maxSwarm: 1,
    overrides: null,
    agentName,
  };
}

const ORG_TEAM: OrgTeamInfo = {
  id: "custom:m3-org",
  name: "M3 Custom Org",
  description: "M3 custom delivery organization",
  revision: 1,
  builtin: false,
  archived: false,
  approverTitle: "Lauren",
  coordination: "adaptive",
  maxActiveAgents: 3,
  allowTemporaryAgents: true,
  slots: [
    slotInfo("lead", "builtin:lander", null, "Lead landing"),
    slotInfo("alpha-exec", "builtin:executor", "lead", "Build alpha"),
    slotInfo("beta-review", "builtin:reviewer", "lead", "Review beta"),
  ],
  edges: [
    { fromSlot: "alpha-exec", toSlot: "beta-review", kind: "chat" },
    { fromSlot: "lead", toSlot: "main", kind: "land" },
  ],
  landing: { mode: "workspaceFiles", approval: "auto", targetBranch: "dev", allowPush: false },
  claimGate: false,
};

const BUILTIN_TEAM: OrgTeamInfo = {
  id: "builtin:engineering-org",
  name: "M3 Builtin Org",
  description: "M3 builtin engineering organization",
  revision: 1,
  builtin: true,
  archived: false,
  approverTitle: "Lauren",
  coordination: "hierarchy",
  maxActiveAgents: 3,
  allowTemporaryAgents: true,
  slots: [
    slotInfo("lead", "builtin:lander", null, "Coordinate builtin work"),
    slotInfo("alpha-exec", "builtin:executor", "lead", "Build builtin features"),
    slotInfo("beta-review", "builtin:reviewer", "lead", "Review builtin changes"),
  ],
  edges: [
    { fromSlot: "alpha-exec", toSlot: "beta-review", kind: "chat" },
    { fromSlot: "lead", toSlot: "main", kind: "land" },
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

function missionPayload(objective: string, projectId: string) {
  return {
    id: MISSION_ID,
    projectId,
    parentId: null,
    forkSeq: null,
    title: "M3 org run",
    objective,
    pipeline: "team",
    autonomy: 1,
    status: "running",
    pauseReason: null,
    priority: 0,
    policy: {} as Record<string, unknown>,
    budget: {},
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
  };
}

async function delay(app: App, ms: number): Promise<void> {
  const until = Date.now() + ms;
  await app.waitUntil(() => Date.now() >= until, { timeout: ms + 2000 });
}

function setupM3OrgMock(options: { language?: string } = {}) {
  const state = {
    notes: [] as DirectedNoteView[],
    limitInbox: [] as LimitInboxItem[],
    directedNotesCalls: 0,
  };
  const teamsById = new Map<string, OrgTeamInfo>([
    [ORG_TEAM.id, ORG_TEAM],
    [BUILTIN_TEAM.id, BUILTIN_TEAM],
  ]);
  teamsById.set("custom:m3-saved", { ...ORG_TEAM, id: "custom:m3-saved" });

  const listPayload = () => ({
    teams: [...teamsById.values()].filter((t) => !t.archived).map(toSummary),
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
        const prev = (body.id ? teamsById.get(body.id) : undefined) ?? ORG_TEAM;
        const prevLanding = prev.landing ?? DEFAULT_LANDING;
        const landing: OrgLandingInfo = {
          mode: body.landing?.mode ?? prevLanding.mode,
          approval: body.landing?.approval ?? prevLanding.approval,
          targetBranch:
            body.landing?.targetBranch !== undefined ? body.landing.targetBranch : prevLanding.targetBranch,
          allowPush: body.landing?.allowPush ?? prevLanding.allowPush,
        };
        const next: OrgTeamInfo = {
          ...prev,
          id: body.id ?? "custom:m3-saved",
          name: body.name,
          description: body.description ?? prev.description,
          approverTitle: body.approverTitle ?? prev.approverTitle,
          coordination: body.coordination ?? prev.coordination,
          maxActiveAgents: body.maxActiveAgents ?? prev.maxActiveAgents,
          allowTemporaryAgents: body.allowTemporaryAgents ?? prev.allowTemporaryAgents,
          revision: prev.revision + 1,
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
          landing,
          claimGate: body.claimGate ?? prev.claimGate ?? false,
        };
        teamsById.set(next.id, next);
        return { team: next };
      },
      "/mission/create": (body) => ({
        mission: {
          ...missionPayload(body.objective, body.projectId || P1.id),
          policy: { ...(body.policy ?? {}) } as Record<string, unknown>,
          budget: { ...(body.budget ?? {}) },
        },
      }),
      "/mission/message": (body) => ({
        mission: missionPayload(body.text, P1.id),
      }),
      "/mission/detail": { changed: false, lastSeq: 0 },
    },
  });

  mock.set(
    DIRECTED_NOTES_ROUTE,
    (() => {
      state.directedNotesCalls += 1;
      return {
        notes: state.notes.map((n) => ({ ...n })),
        limitInbox: state.limitInbox.map((l) => ({ ...l })),
      };
    }) as never,
  );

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

async function startOrgRun(app: App, mock: ForgeMock, objective: string): Promise<void> {
  await app.waitUntil(() => app.value("id:team-org-name-input") === ORG_TEAM.name, { timeout: 5000 });
  await app.waitFor("id:team-org-run", { timeout: 3000 });
  await app.clear("id:team-org-run-objective");
  await app.type("id:team-org-run-objective", objective);
  const createBefore = mock.count("/mission/create");
  await app.press("id:team-org-run");
  await app.waitUntil(() => mock.count("/mission/create") > createBefore, { timeout: 5000 });
  await app.waitFor("id:org-collab-panel", { timeout: 5000 });
}

describe("M3 team landing policy and directed collaboration UI", () => {
  test("M3-15 landing policy and claim gate controls echo detail and save exact policy fields", async () => {
    const { mock } = setupM3OrgMock();
    const app = await openTeamPage(mock);

    await app.waitFor("id:team-landing-target-branch-input", { timeout: 5000 });
    await app.waitUntil(() => app.value("id:team-org-name-input") === ORG_TEAM.name, { timeout: 5000 });
    await app.waitUntil(() => app.value("id:team-landing-target-branch-input") === "dev", { timeout: 3000 });

    expect(app.value("id:team-landing-target-branch-input")).toBe("dev");
    expect(app.shows("id:team-landing-mode-workspaceFiles")).toBe(true);
    expect(app.shows("id:team-landing-mode-commitBranch")).toBe(true);
    expect(app.shows("id:team-landing-approval-auto")).toBe(true);
    expect(app.shows("id:team-landing-approval-human")).toBe(true);

    await app.press("id:team-landing-mode-commitBranch");
    await app.press("id:team-landing-approval-human");
    await app.clear("id:team-landing-target-branch-input");
    await app.type("id:team-landing-target-branch-input", "main");
    await app.waitUntil(() => app.value("id:team-landing-target-branch-input") === "main", { timeout: 2000 });
    await app.press("id:team-landing-allow-push");
    await app.press("id:team-claim-gate");

    await app.press("id:team-org-save");
    await app.waitUntil(() => mock.count("/teams/save") >= 1, { timeout: 5000 });
    await app.waitUntil(() => mock.last("/teams/save")?.body.landing != null, { timeout: 3000 });

    const body = mock.last("/teams/save")?.body;
    expect(body).toBeTruthy();
    expect(body?.landing?.mode).toBe("commitBranch");
    expect(body?.landing?.approval).toBe("human");
    expect(body?.landing?.targetBranch).toBe("main");
    expect(body?.landing?.allowPush).toBe(true);
    expect(body?.claimGate).toBe(true);

    // Positive control: omitted landing/claimGate on detail falls back to safe defaults.
    await selectTemplate(app, BUILTIN_TEAM);
    await app.waitFor("id:team-landing-target-branch-input", { timeout: 5000 });
    await app.waitUntil(() => app.value("id:team-org-name-input") === BUILTIN_TEAM.name, { timeout: 5000 });
    await app.waitUntil(() => app.value("id:team-landing-target-branch-input") !== null, { timeout: 3000 });

    // Nudge branch field so the draft is dirty without touching the defaulted policy toggles.
    await app.clear("id:team-landing-target-branch-input");
    await app.type("id:team-landing-target-branch-input", "main");

    const savesBeforeBuiltin = mock.count("/teams/save");
    await app.press("id:team-org-save");
    await app.waitUntil(() => mock.count("/teams/save") > savesBeforeBuiltin, { timeout: 5000 });

    const builtinBody = mock.last("/teams/save")?.body;
    expect(builtinBody?.id).toBe(BUILTIN_TEAM.id);
    expect(builtinBody?.landing?.mode).toBe("workspaceFiles");
    expect(builtinBody?.landing?.approval).toBe("auto");
    expect(builtinBody?.landing?.allowPush).toBe(false);
    expect(builtinBody?.claimGate).toBe(false);
  });

  test("M3-16 directed collab panel target selection send toSlot notes refresh and limit indicator", async () => {
    const { mock, state } = setupM3OrgMock();
    const app = await openTeamPage(mock);

    await startOrgRun(app, mock, "M3 directed run objective");
    expect(app.shows("id:org-collab-panel")).toBe(true);
    expect(app.shows("id:org-collab-limit")).toBe(false);

    const targetBtn = "id:org-collab-target-" + agentDomId("alpha-exec");
    await app.waitFor(targetBtn, { timeout: 3000 });
    await app.press(targetBtn);
    await app.clear("id:org-collab-message-input");
    await app.type("id:org-collab-message-input", "UI_DIRECT_MSG_1");

    state.notes = [{ fromSlot: "lead", toSlot: "alpha-exec", text: "NOTE_BACKEND_ALPHA_55", ts: 1 }];
    const notesCallsBefore = mock.count(DIRECTED_NOTES_ROUTE);
    await app.press("id:org-collab-send");
    await app.waitUntil(
      () => mock.count("/mission/message") >= 1 && mock.count(DIRECTED_NOTES_ROUTE) > notesCallsBefore,
      { timeout: 5000 },
    );
    await app.waitUntil(() => textIncludes(app, "NOTE_BACKEND_ALPHA_55"), { timeout: 3000 });

    const firstMsg = mock.last("/mission/message")?.body;
    expect(firstMsg?.id).toBe(MISSION_ID);
    expect(firstMsg?.text).toBe("UI_DIRECT_MSG_1");
    expect(firstMsg?.toSlot).toBe("alpha-exec");
    expect(textIncludes(app, "NOTE_BACKEND_ALPHA_55")).toBe(true);
    expect(textIncludes(app, "alpha-exec")).toBe(true);

    // Broadcast sends without a specific toSlot.
    await app.press("id:org-collab-target-all");
    await app.clear("id:org-collab-message-input");
    await app.type("id:org-collab-message-input", "UI_BROADCAST_MSG");
    const msgBeforeBroadcast = mock.count("/mission/message");
    await app.press("id:org-collab-send");
    await app.waitUntil(() => mock.count("/mission/message") > msgBeforeBroadcast, { timeout: 5000 });

    const broadcastMsg = mock.last("/mission/message")?.body;
    expect(broadcastMsg?.id).toBe(MISSION_ID);
    expect(broadcastMsg?.text).toBe("UI_BROADCAST_MSG");
    expect(broadcastMsg?.toSlot == null).toBe(true);

    // Empty message is blocked locally (negative guard with positive controls above).
    await app.clear("id:org-collab-message-input");
    const msgBeforeEmpty = mock.count("/mission/message");
    await app.press("id:org-collab-send");
    await delay(app, 300);
    expect(mock.count("/mission/message")).toBe(msgBeforeEmpty);

    // Limit escalation indicator appears only when limitInbox is non-empty.
    state.limitInbox = [
      {
        id: "inbox-limit-1",
        kind: "peer_exchange_limit",
        status: "open",
        payload: { fromSlot: "alpha-exec", toSlot: "beta-review" },
      },
    ];
    const notesBeforeLimitRefresh = mock.count(DIRECTED_NOTES_ROUTE);
    await app.press("id:org-collab-refresh");
    await app.waitUntil(
      () => mock.count(DIRECTED_NOTES_ROUTE) > notesBeforeLimitRefresh && app.shows("id:org-collab-limit"),
      { timeout: 3000 },
    );
    expect(app.shows("id:org-collab-limit")).toBe(true);

    state.limitInbox = [];
    const notesBeforeClearRefresh = mock.count(DIRECTED_NOTES_ROUTE);
    await app.press("id:org-collab-refresh");
    await app.waitUntil(
      () => mock.count(DIRECTED_NOTES_ROUTE) > notesBeforeClearRefresh && !app.shows("id:org-collab-limit"),
      { timeout: 3000 },
    );
    expect(app.shows("id:org-collab-limit")).toBe(false);
  });

  test("M3-17 english locale M3 landing controls and directed collab panel render without Chinese or leaked keys", async () => {
    setLocale("zh");
    try {
      const { mock } = setupM3OrgMock({ language: "en" });
      const app = await openTeamPage(mock);

      await app.waitFor("id:team-landing-target-branch-input", { timeout: 5000 });
      await startOrgRun(app, mock, "M3 english locale directed objective");
      await app.press("id:org-slot-node-" + agentDomId("alpha-exec"));
      await app.waitFor("id:org-slot-inspector", { timeout: 3000 });
      await app.press("id:org-collab-target-" + agentDomId("alpha-exec"));

      // Positive control: M3 panels/controls are rendered during the locale audit.
      expect(app.shows("id:team-landing-mode-commitBranch")).toBe(true);
      expect(app.shows("id:team-claim-gate")).toBe(true);
      expect(app.shows("id:org-collab-panel")).toBe(true);
      expect(app.shows("id:org-collab-send")).toBe(true);

      const keySet = new Set<string>(Object.keys(zh));
      const cjk: string[] = [];
      const leaks: string[] = [];
      for (const raw of app.texts()) {
        const text = raw.trim();
        if (!text) continue;
        if (/[\u4e00-\u9fff]/.test(text) && text !== "简体中文") cjk.push(text.slice(0, 70));
        if (
          keySet.has(text) ||
          text.split(" · ").some((part) => keySet.has(part.trim())) ||
          text.includes("orgTeam.") ||
          text.includes("orgCollab.")
        ) {
          leaks.push(text.slice(0, 80));
        }
      }
      expect(cjk.join(" | ")).toBe("");
      expect(leaks.join(" | ")).toBe("");
    } finally {
      setLocale("zh");
    }
  });
});
