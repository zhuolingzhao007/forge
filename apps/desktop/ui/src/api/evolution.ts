import type { EvolutionViewScope, ScopeMode } from "../lib/evolutionScope";
import type {
  ActiveRevision, EvolutionEffectivenessRow, EvolutionExperiment, EvolutionInsightApplyResult,
  EvolutionInsightFinding, EvolutionInsightsResult, EvolutionJobState, EvolutionOpportunity,
  EvolutionProposal, EvolutionSampleRecord, JsonValue, LabCandidate, PromotionRecord, RuntimeBundle,
} from "../types";
import type { Query, Route } from "./routes";

type View = { project_id?: string; view_scope: EvolutionViewScope; limit?: number };
type Opportunities = { opportunities: EvolutionOpportunity[] };
type Activation = { promotion: PromotionRecord; active: ActiveRevision };
type Approval = { approved_by: string; project_id?: string; scope_mode?: ScopeMode };
type StartedJob = { jobId: string; status: "running" };
type CreatedProposal = { proposal: EvolutionProposal; proposalId: string };
type BundleChange = { promotion: PromotionRecord; pointer: ActiveRevision };
type BundleRollback = BundleChange & { activeBundle: RuntimeBundle | null; activationNotice?: string };
type BundleScope = { scope_kind?: string; scope_id?: string };
export type CodePatchFile = { path: string; content: string; expected_blake3?: string };
export type CodePatch = { summary: string; files: [CodePatchFile, ...CodePatchFile[]] };
type SourceFile =
  | { path: string; exists: false; content: "" }
  | { path: string; exists: true; content: string; blake3: string; totalLines: number; truncated: boolean };
type AutoPolicy = { min_confidence?: number; min_occurrences?: number; max_proposals?: number };
type DraftInput = {
  observation_kind: string;
  category: string;
  occurrences: number;
  distinct_runs: number;
  confidence: number;
  suggested_target_kind: string;
  evidence: { subject: JsonValue; metrics: JsonValue; severity: number; run: string }[];
  project_id: string;
};

type AtLeastOne<T> = { [K in keyof T]: Pick<T, K> & Partial<T> }[keyof T];
type ModelSelection = { provider?: never; model?: never } | { provider: string; model: string } | { provider: null; model: null };
type AgentMutation =
  | { kind: "enable_skill" | "disable_skill"; skill: string }
  | { kind: "set_instructions"; instructions: string }
  | ({ kind: "set_tools" } & AtLeastOne<{ required: string[]; optional: string[] }>)
  | ({ kind: "set_context_policy" } & AtLeastOne<{
    max_initial_tokens: number; max_knowledge_tokens: number; max_source_tokens: number;
  }>)
  | ({ kind: "set_model_policy"; strategy?: string; preferred_tier?: string; allow_fallback?: boolean } & ModelSelection);

export type AutoEvolutionReport = {
  scanned_opportunities: number;
  open_opportunities: number;
  created_proposals: EvolutionProposal[];
  skipped_kinds: string[];
  skip_reasons: { kind: string; reason: string; detail: string }[];
};

export type EvolutionRoutes = {
  "/evolution/opportunities": Route<View, Opportunities>;
  "/evolution/scan": Route<View, Opportunities>;
  "/evolution/proposals": Route<View, { proposals: EvolutionProposal[] }>;
  "/evolution/experiments": Route<{ limit: number; proposal_id?: string }, { experiments: EvolutionExperiment[] }>;
  "/evolution/promotions": Route<View, { promotions: PromotionRecord[] }>;
  "/evolution/active": Route<View, { active: ActiveRevision[] }>;
  "/evolution/effectiveness": Route<View, { rows: EvolutionEffectivenessRow[] }>;
  "/evolution/draft_inputs": Query<
    { inputs: DraftInput[] },
    AutoPolicy & { project_id?: string; view_scope?: EvolutionViewScope }
  >;
  "/evolution/auto_evolve": Route<
    View & AutoPolicy & { use_model: boolean },
    { report: AutoEvolutionReport; drafts: number; drafted_by: string; model_error: string | null }
  >;
  "/evolution/insights/analyze": Route<{ limit: number; projectId?: string }, EvolutionInsightsResult>;
  "/evolution/insights/apply": Route<
    { findings: EvolutionInsightFinding[]; projectId?: string }, EvolutionInsightApplyResult
  >;
  "/evolution/promote": Route<
    Approval & { proposal_id: string; scope_mode: ScopeMode; force?: boolean; override_reason?: string }, Activation
  >;
  "/evolution/rollback": Route<Approval & { target_kind: string; target_id: string }, Activation>;
  "/evolution/reject": Route<{ proposal_id: string }, { proposal: EvolutionProposal }>;
  "/evolution/send_to_lab": Route<{ proposal_id: string; workspace: string }, { candidate: LabCandidate }>;
  "/evolution/experiment/create": Route<
    { proposal_id: string; specification: Record<string, unknown> }, { experiment: EvolutionExperiment }
  >;
  "/evolution/experiment/samples": Route<{ experiment_id: string }, { samples: EvolutionSampleRecord[] }>;
  "/evolution/experiment/sample": Route<Omit<EvolutionSampleRecord, "id" | "created_at">, { sample: EvolutionSampleRecord }>;
  "/evolution/experiment/compare": Route<
    { experiment_id: string; baseline: string; candidate: string; min_paired_samples: number; requires_approval: boolean },
    { comparison: { decision: string; baseline_variant: string; candidate_variant: string } }
  >;
  "/evolution/experiment/replay": Route<{ proposal_id: string; fixtureDir?: string; repetitions: number }, StartedJob>;
  "/evolution/job/status": Route<{ jobId: string }, EvolutionJobState>;
  "/evolution/fixtures/default": Query<{ defaultFixtureDir: string }>;
  "/evolution/code/active": Query<{
    activeBundle: RuntimeBundle | null;
    bundles: RuntimeBundle[];
    desktopUiActive: Record<string, unknown> | null;
    defaultRepo: string | null;
    defaultFixtureDir: string;
  }>;
  "/evolution/code/draft": Route<
    { instruction: string; proposalId?: string; forgeRepo?: string; modelRef?: string; targetPaths?: string[] }, StartedJob
  >;
  "/evolution/code/propose": Route<CodePatch & { hypothesis: string; forgeRepo?: string }, CreatedProposal>;
  "/evolution/code/context": Route<{ paths: string[]; forgeRepo?: string }, { files: SourceFile[] }>;
  "/evolution/code/build-eval": Route<{ proposalId: string; forgeRepo?: string; repetitions?: number }, StartedJob>;
  "/evolution/code/agent-replay": Route<{ proposalId: string; fixtureDir?: string; modelRef?: string }, StartedJob>;
  "/evolution/code/package": Route<{ proposalId: string; label?: string }, { bundle: RuntimeBundle }>;
  "/evolution/code/promote": Route<
    { proposalId: string; approvedBy: string; overrideReason?: string },
    BundleChange & { bundle: RuntimeBundle; activationNotice: string }
  >;
  "/evolution/code/rollback": Route<{ proposalId: string; approvedBy: string }, BundleRollback>;
  "/evolution/code/bundle/rollback": Route<{ approvedBy: string }, BundleRollback>;
  "/evolution/propose_agent": Route<
    { agent_id: string; hypothesis: string; mutation: AgentMutation; opportunity_id?: string },
    { proposal: EvolutionProposal }
  >;
  "/evolution/propose_config": Route<
    { target_kind: string; target_id: string; hypothesis: string; config: Record<string, unknown> }, CreatedProposal
  >;

  "/lab/improvements": Query<Opportunities & { proposals: EvolutionProposal[] }, { limit?: number }>;
  "/lab/candidates": Route<{ limit: number }, { candidates: LabCandidate[] }>;
  "/lab/releases": Route<{ limit: number; target?: string }, { bundles: RuntimeBundle[]; active: ActiveRevision[] }>;
  "/lab/active": Route<BundleScope & { target: string }, { active: RuntimeBundle | null }>;
  "/lab/candidate/create": Route<{ project_id?: string; snapshot_id: string }, { candidate: LabCandidate }>;
  "/lab/candidate/build": Route<{ candidate_id: string }, { jobId: string }>;
  "/lab/promote": Route<BundleScope & { bundle_id: string; approved_by: string }, Activation>;
  "/lab/rollback": Route<BundleScope & { target: string; approved_by: string }, Activation>;
};
