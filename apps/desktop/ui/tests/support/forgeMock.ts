import { open, type App, type OpenOptions } from "nsh/test";

/** A route handler receives the parsed JSON request body. */
export type MockHandler = (body: any) => unknown | Promise<unknown>;
export type MockRoute = unknown | MockHandler;

export type ForgeMockCall = { route: string; body: any };

export type ForgeMock = {
  routes: Record<string, MockRoute>;
  calls: ForgeMockCall[];
  modules: NonNullable<OpenOptions["modules"]>;
  set(route: string, value: MockRoute): void;
  count(route: string): number;
  last(route: string): ForgeMockCall | undefined;
};

export type ForgeMockOptions = {
  /** Shallow overrides merged into the /bootstrap response; `settings` merges deeply. */
  bootstrap?: Record<string, any>;
  routes?: Record<string, MockRoute>;
};

export const DEFAULT_UI_SETTINGS = {
  model: "auto",
  projectId: null,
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

/**
 * An isolated Forge backend for headless UI tests: replaces `ui-native`'s
 * `ForgeApi.request` so no Rust backend, database or real `~/.forge` data is
 * touched. Unknown routes answer `{}` (never throw) and every request is
 * recorded in `calls`.
 */
export function createForgeMock(options: ForgeMockOptions = {}): ForgeMock {
  const baseBootstrap: Record<string, any> = {
    projects: [],
    runs: [],
    missions: [],
    models: [],
    providers: [],
    settings: { ...DEFAULT_UI_SETTINGS },
    dataDir: "/tmp/forge-ui-test",
    appVersion: "test",
    piDir: "",
    legacyPiDir: "",
    live: {},
  };
  const bootstrap: Record<string, any> = {
    ...baseBootstrap,
    ...(options.bootstrap || {}),
    settings: {
      ...DEFAULT_UI_SETTINGS,
      ...(options.bootstrap && options.bootstrap.settings ? options.bootstrap.settings : {}),
    },
  };
  const routes: Record<string, MockRoute> = {
    "/bootstrap": (body: { listsOnly?: boolean }) => body.listsOnly
      ? { projects: bootstrap.projects, runs: bootstrap.runs }
      : bootstrap,
    "/agents": { agents: [] },
    "/skills": { skills: [] },
    "/live": { runs: {} },
    "/mission/list": { missions: [] },
    ...(options.routes || {}),
  };
  const calls: ForgeMockCall[] = [];
  const request = (route: string, rawBody: string): Promise<string> => {
    let body: any = {};
    try {
      body = rawBody ? JSON.parse(rawBody) : {};
    } catch {
      body = rawBody;
    }
    calls.push({ route, body });
    const entry = routes[route];
    const run = async () => {
      const value = typeof entry === "function" ? await entry(body) : entry;
      return JSON.stringify(value === undefined ? {} : value);
    };
    return run();
  };
  return {
    routes,
    calls,
    modules: {
      "ui-native": {
        "ForgeApi.request": request,
      },
    },
    set(route: string, value: MockRoute) {
      routes[route] = value;
    },
    count(route: string) {
      return calls.filter((c) => c.route === route).length;
    },
    last(route: string) {
      const matches = calls.filter((c) => c.route === route);
      return matches.length ? matches[matches.length - 1] : undefined;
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
export function evolutionRoutes(overrides: Record<string, MockRoute> = {}): Record<string, MockRoute> {
  const routes: Record<string, MockRoute> = {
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
    "/evolution/experiment/samples": (body: any) => ({
      samples:
        body && body.experiment_id === experiment.evaluated.id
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
      },
      drafted_by: "rule",
      model_error: null,
    },
    "/evolution/experiment/create": (body: any) => ({
      experiment: {
        id: "exp-new-1",
        proposal_id: body ? body.proposal_id : "",
        specification: {},
        baseline_fingerprint: "",
        evaluator_fingerprint: "",
        status: "planned",
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
      },
    }),
    "/evolution/experiment/sample": (body: any) => ({
      sample: {
        id: "sample-new-1",
        experiment_id: body ? body.experiment_id : "",
        fixture_id: body ? body.fixture_id : "f1",
        variant_id: body ? body.variant_id : "baseline",
        repetition: body ? body.repetition || 0 : 0,
        execution_success: true,
        checks_passed: !!(body && body.checks_passed),
        task_success: !!(body && body.task_success),
        duration_ms: body ? Number(body.duration_ms) || 0 : 0,
        created_at: 1_700_000_000_000,
      },
    }),
    "/evolution/experiment/compare": {
      comparison: { decision: "Promote", baseline_variant: "baseline", candidate_variant: "candidate" },
    },
    "/evolution/promote": (body: any) => ({
      promotion: {
        id: "promo-new-1",
        target_kind: "context_policy",
        target_id: "global",
        decision: "promoted",
        approved_by: body ? body.approved_by : null,
        override_reason: body && body.force ? body.override_reason : null,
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
    "/evolution/reject": { proposal: { id: "prop-skill-1", status: "rejected" } },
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
