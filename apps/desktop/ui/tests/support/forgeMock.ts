import { open, type App, type OpenOptions } from "nsh/test";
import { createApi, type Bootstrap, type Path, type RequestBody, type ResponseBody } from "../../src/api";
import type { ProjectOverview } from "../../src/api/generated";
import type { Catalog } from "../../src/api/settings";
import type { Project, UiSettings } from "../../src/types";
export type MockHandler<P extends Path> = (body: RequestBody<P>) => ResponseBody<P> | Promise<ResponseBody<P>>;
export type MockRoute<P extends Path> = ResponseBody<P> | MockHandler<P>;
export type MockRoutes = { [P in Path]?: MockRoute<P> };
type CallsByPath = { [P in Path]: { route: P; body: RequestBody<P> } };
export type ForgeMockCall<P extends Path = Path> = CallsByPath[P];

export type ForgeMock = {
  api: ReturnType<typeof createApi>;
  routes: MockRoutes;
  calls: ForgeMockCall[];
  modules: NonNullable<OpenOptions["modules"]>;
  set<P extends Path>(route: P, value: MockRoute<P>): void;
  count(route: Path): number;
  last<P extends Path>(route: P): ForgeMockCall<P> | undefined;
};

export type BootstrapOverrides = Partial<Omit<Bootstrap, "settings">> & { settings?: Partial<UiSettings> };
export type ForgeMockOptions = { bootstrap?: BootstrapOverrides; routes?: MockRoutes };
export const EMPTY_CATALOG: Catalog = { models: [], providers: [], piDir: "", modelConfigError: null };

export const DEFAULT_UI_SETTINGS = {
  model: "auto",
  projectId: null,
  scope: "full" as const,
  theme: null,
  codeTheme: "default",
  contextMode: false,
  showShortcutHints: false,
  thinkingLevel: "medium",
  sandboxTier: "workspace",
  defaultApprovalPolicy: "allow",
  defaultMaxAgents: 3,
  missionConfirmMode: "key",
  onboardingDone: true,
};

export function projectOverview(project: Project, overrides: Partial<ProjectOverview> = {}): ProjectOverview {
  return {
    projectId: project.id, root: project.root, phase: "empty", generation: 1, revision: 1, updatedAt: 1,
    provider: "builtin", activeProvider: "builtin", externalAvailable: false, replaced: false, collapsed: false,
    git: false, modules: [], module: "", rules: [], commands: [], configDraft: "", issues: [],
    files: 0, total: 0, symbols: 0, skipped: 0, currentPath: "", recent: [], freshness: "current",
    ...overrides,
  };
}

/** Replaces the JSON bridge. Unconfigured routes fail like unrecognized native requests. */
export function createForgeMock(options: ForgeMockOptions = {}): ForgeMock {
  const bootstrap: Bootstrap = {
    ...EMPTY_CATALOG,
    projects: [],
    runs: [],
    missions: [],
    dataDir: "/tmp/forge-ui-test",
    appVersion: "test",
    legacyPiDir: "",
    live: {},
    ...options.bootstrap,
    settings: { ...DEFAULT_UI_SETTINGS, ...options.bootstrap?.settings },
  };
  const workspaces = new Map(bootstrap.projects.map((p) => [p.id, projectOverview(p)]));
  const overview = (id: string) => {
    const data = workspaces.get(id);
    if (!data) throw new Error("Unknown project: " + id);
    return data;
  };
  const routes: MockRoutes = {
    "/bootstrap": (body) => body.listsOnly
      ? { projects: bootstrap.projects, runs: bootstrap.runs }
      : bootstrap,
    "/agents": { agents: [] },
    "/skills": { skills: [] }, "/plugins": { plugins: [], errors: [] }, "/plugins/set": { plugins: [], errors: [] },
    "/plugins/config": { plugins: [], errors: [] },
    "/live": { runs: {} },
    "/sync/wait": { version: { epoch: "mock", runs: 0, mission: 0, trace: 0, project: 0 }, timedOut: true },
    "/mission/list": { missions: [] },
    "/mission/events": { events: [] },
    "/mission/trace": { trace: [] },
    "/settings": (body) => ({ ...EMPTY_CATALOG, settings: { ...bootstrap.settings, ...body } }),
    "/thread/approvals": { commandPrefixes: [], actions: [] },
    "/project/prepare": ({ projectId, action, ...prefs }) => {
      const data = overview(projectId);
      if (action === "pause") data.phase = "paused";
      if (action === "resume" || action === "rebuild") data.phase = "scanning";
      return Object.assign(data, prefs);
    },
    "/project/status": ({ projectId }) => overview(projectId),
    "/project/tree": { files: [], truncated: false },
    ...options.routes,
  };
  const calls: ForgeMockCall[] = [];
  const request = async <P extends Path>(route: P, rawBody: string): Promise<string> => {
    const body: RequestBody<P> = JSON.parse(rawBody || "{}");
    // JSON carries the request for this route. TS cannot correlate two generic fields in a union.
    calls.push({ route, body } as ForgeMockCall<P>);
    const entry: MockRoute<P> | undefined = routes[route];
    if (entry === undefined) throw new Error("Unconfigured Forge route: " + route);
    const value = typeof entry === "function" ? await entry(body) : entry;
    return JSON.stringify(value);
  };
  return {
    api: createApi(request),
    routes,
    calls,
    modules: { "ui-native": { "ForgeApi.request": request } },
    set<P extends Path>(route: P, value: MockRoute<P>) {
      Object.assign(routes, { [route]: value });
    },
    count(route) {
      return calls.filter((c) => c.route === route).length;
    },
    last<P extends Path>(route: P) {
      return calls.findLast((call): call is ForgeMockCall<P> => call.route === route);
    },
  };
}

/**
 * Opens the real App entry with a mocked backend on a desktop-sized viewport.
 * `open()` resolves its entry relative to the calling test file, so tests in
 * `tests/ui/` pass `../..` (the app root where `App.tsx` lives).
 */
export function openForge(mock: ForgeMock, options: Partial<OpenOptions> = {}, entry = "../.."): Promise<App> {
  const modules = options.modules ? { ...mock.modules, ...options.modules } : mock.modules;
  return open(entry, {
    width: 1280,
    height: 900,
    ...options,
    modules,
  });
}

export function textIncludes(app: App, text: string): boolean {
  return app.texts().some((value) => value.includes(text));
}

/** Resolves once some visible text contains `text`; rejects with the visible texts on timeout. */
export async function waitText(app: App, text: string, timeout = 4000): Promise<void> {
  await app.waitUntil(() => textIncludes(app, text), { timeout });
}

export const opportunity = {
  repeatedCommand: {
    id: "opp-cmd-1",
    category: "tool",
    observation_kind: "repeated_command",
    occurrence_count: 9,
    distinct_runs: 2,
    confidence: 0.95,
    estimated_benefit: { avoided_ms: 18000, observations: 9, severity: 2 },
    status: "open",
    revision: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
  },
  repeatedRead: {
    id: "opp-read-1",
    category: "context",
    observation_kind: "repeated_file_read",
    occurrence_count: 2,
    distinct_runs: 1,
    confidence: 0.55,
    estimated_benefit: { avoided_ms: 2000, observations: 2, severity: 2 },
    status: "open",
    revision: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
  },
};

export const proposal = {
  knowledgePromoted: {
    id: "prop-knowledge-1",
    opportunity_id: "opp-cmd-1",
    target_kind: "knowledge",
    target_id: null,
    baseline_revision: null,
    candidate_revision: null,
    hypothesis: "repeated_command 类观测在 2 次运行中累计出现 9 次（置信度 0.95）。",
    proposed_change: {
      kind: "experience",
      title: "复用重复命令的结果",
      rule: "相同命令直接复用上一次输出或缓存结果。",
      scope: { category: "tool", observation_kind: "repeated_command" },
      auto_key: "repeated_command",
      generated_by: "rule",
    },
    risk: "low",
    status: "promoted",
    revision: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_100_000,
  },
  skillUnvalidated: {
    id: "prop-skill-1",
    opportunity_id: null,
    target_kind: "skill",
    target_id: "evolved-successful-strategy",
    baseline_revision: 0,
    candidate_revision: 1,
    hypothesis: "successful_strategy 类观测在 2 次运行中出现 2 次，提炼为技能。",
    proposed_change: {
      kind: "skill",
      skill_id: "evolved-successful-strategy",
      title: "复用已验证的交付路径",
      rule: "先定向读取 → 最小编辑 → 运行定向验证。",
      content: "---\nname: evolved-successful-strategy\ndescription: 复用已验证的交付路径\n---\n\n# 复用已验证的交付路径\n",
      auto_key: "successful_strategy",
      generated_by: "llm",
    },
    risk: "low",
    status: "candidate",
    revision: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_200_000,
  },
  configValidated: {
    id: "prop-config-1",
    opportunity_id: "opp-read-1",
    target_kind: "context_policy",
    target_id: "global",
    baseline_revision: 0,
    candidate_revision: 1,
    hypothesis: "repeated_file_read 类观测反复出现，建议收紧全局上下文预算。",
    proposed_change: {
      kind: "config",
      title: "收紧全局上下文预算",
      config: { max_total_tokens: 4500 },
      auto_key: "repeated_file_read",
      generated_by: "rule",
    },
    risk: "medium",
    status: "eligible",
    revision: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_300_000,
  },
  knowledgeRejected: {
    id: "prop-rejected-1",
    opportunity_id: null,
    target_kind: "knowledge",
    target_id: null,
    baseline_revision: null,
    candidate_revision: null,
    hypothesis: "一个被实验拒绝的候选。",
    proposed_change: {
      kind: "experience",
      title: "被拒绝的候选",
      rule: "这条规则没有通过实验。",
      scope: {},
      generated_by: "rule",
    },
    risk: "low",
    status: "rejected",
    revision: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_400_000,
  },
};

export const experiment = {
  evaluated: {
    id: "exp-eval-1",
    proposal_id: "prop-config-1",
    specification: {},
    baseline_fingerprint: "context_policy:global:0",
    evaluator_fingerprint: "default",
    status: "evaluated",
    started_at: 1_700_000_000_000,
    finished_at: 1_700_000_500_000,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_500_000,
  },
};

export const sample = {
  baselinePass: {
    id: "sample-1",
    experiment_id: "exp-eval-1",
    fixture_id: "f1",
    variant_id: "baseline",
    repetition: 0,
    execution_success: true,
    checks_passed: true,
    task_success: true,
    duration_ms: 1000,
    metrics: {},
    created_at: 1_700_000_000_000,
  },
  candidatePass: {
    id: "sample-2",
    experiment_id: "exp-eval-1",
    fixture_id: "f1",
    variant_id: "candidate",
    repetition: 0,
    execution_success: true,
    checks_passed: true,
    task_success: true,
    duration_ms: 800,
    metrics: {},
    created_at: 1_700_000_000_000,
  },
};

export const effectivenessRow = {
  improved: {
    target_kind: "knowledge",
    target_id: "exp-auto-1",
    title: "同一文件不重复整读",
    observation_kind: "repeated_file_read",
    promoted_at: 1_700_000_000_000,
    rolled_back_at: null,
    occurrences_before: 4,
    occurrences_after: 1,
    runs_before: 4,
    runs_after: 5,
    rate_before: 1,
    rate_after: 0.2,
    change_pct: -80,
    verdict: "improved",
    applied_count: 3,
    confidence: 0.9,
    status: "active",
    rollback_recommended: false,
  },
  regressed: {
    target_kind: "context_policy",
    target_id: "global",
    title: "收紧全局上下文预算",
    observation_kind: "repeated_file_read",
    promoted_at: 1_700_000_000_000,
    rolled_back_at: null,
    occurrences_before: 2,
    occurrences_after: 5,
    runs_before: 4,
    runs_after: 2,
    rate_before: 0.5,
    rate_after: 2.5,
    change_pct: 400,
    verdict: "regressed",
    applied_count: 0,
    confidence: null,
    status: null,
    rollback_recommended: true,
  },
};

/** Routes for the Evolution Center with representative opportunities, proposals, experiments and effectiveness. */
export function evolutionRoutes(overrides: MockRoutes = {}): MockRoutes {
  const routes: MockRoutes = {
    "/evolution/opportunities": {
      opportunities: [opportunity.repeatedCommand, opportunity.repeatedRead],
    },
    "/evolution/proposals": {
      proposals: [
        proposal.knowledgePromoted,
        proposal.skillUnvalidated,
        proposal.configValidated,
        proposal.knowledgeRejected,
      ],
    },
    "/evolution/experiments": { experiments: [experiment.evaluated] },
    "/evolution/experiment/samples": (body) => ({
      samples:
        body.experiment_id === experiment.evaluated.id
          ? [sample.baselinePass, sample.candidatePass]
          : [],
    }),
    "/evolution/active": {
      active: [
        {
          target_kind: "skill",
          target_id: "evolved-successful-strategy",
          scope_kind: "global",
          scope_id: "*",
          active_revision: 1,
          previous_revision: 1,
          generation: 2,
          updated_at: 1_700_000_000_000,
        },
        {
          target_kind: "context_policy",
          target_id: "global",
          scope_kind: "global",
          scope_id: "*",
          active_revision: 1,
          previous_revision: 0,
          generation: 1,
          updated_at: 1_700_000_000_000,
        },
        {
          target_kind: "knowledge",
          target_id: "exp-auto-1",
          scope_kind: "global",
          scope_id: "*",
          active_revision: 1,
          previous_revision: null,
          generation: 1,
          updated_at: 1_700_000_000_000,
        },
      ],
    },
    "/evolution/promotions": {
      promotions: [
        {
          id: "promo-1",
          target_kind: "knowledge",
          target_id: "exp-auto-1",
          old_revision: null,
          new_revision: 1,
          decision: "promoted",
          approved_by: "本地用户",
          created_at: 1_700_000_000_000,
          rolled_back_at: null,
          override_reason: null,
          evidence_json: { samples: 2 },
        },
        {
          id: "promo-2",
          target_kind: "skill",
          target_id: "evolved-successful-strategy",
          old_revision: 0,
          new_revision: 1,
          decision: "promoted",
          approved_by: "本地用户",
          created_at: 1_700_000_000_000,
          rolled_back_at: null,
          override_reason: "reviewed manually",
          evidence_json: { override: true },
        },
      ],
    },
    "/evolution/effectiveness": {
      rows: [effectivenessRow.improved, effectivenessRow.regressed],
    },
    "/evolution/auto_evolve": {
      report: {
        scanned_opportunities: 2,
        open_opportunities: 2,
        created_proposals: [],
        skipped_kinds: [],
        skip_reasons: [],
      },
      drafts: 0,
      drafted_by: "rule",
      model_error: null,
    },
    "/evolution/experiment/create": (body) => ({
      experiment: {
        id: "exp-new-1",
        proposal_id: body.proposal_id,
        specification: {},
        baseline_fingerprint: "",
        evaluator_fingerprint: "",
        status: "planned",
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
      },
    }),
    "/evolution/experiment/sample": (body) => ({
      sample: {
        id: "sample-new-1",
        ...body,
        created_at: 1_700_000_000_000,
      },
    }),
    "/evolution/experiment/compare": {
      comparison: { decision: "Promote", baseline_variant: "baseline", candidate_variant: "candidate" },
    },
    "/evolution/promote": (body) => ({
      promotion: {
        id: "promo-new-1",
        target_kind: "context_policy",
        target_id: "global",
        decision: "promoted",
        approved_by: body.approved_by,
        override_reason: body.force ? body.override_reason : null,
        created_at: 1_700_000_000_000,
      },
      active: {
        target_kind: "context_policy",
        target_id: "global",
        scope_kind: "global",
        scope_id: "*",
        active_revision: 1,
        previous_revision: 0,
        generation: 2,
        updated_at: 1_700_000_000_000,
      },
    }),
    "/evolution/reject": { proposal: { ...proposal.skillUnvalidated, status: "rejected" } },
    "/evolution/rollback": {
      promotion: {
        id: "promo-rb-1",
        target_kind: "knowledge",
        target_id: "exp-auto-1",
        decision: "rolled_back",
        approved_by: "本地用户",
        created_at: 1_700_000_000_000,
      },
      active: {
        target_kind: "knowledge",
        target_id: "exp-auto-1",
        scope_kind: "global",
        scope_id: "*",
        active_revision: 0,
        previous_revision: 1,
        generation: 2,
        updated_at: 1_700_000_000_000,
      },
    },
    ...overrides,
  };
  return routes;
}
