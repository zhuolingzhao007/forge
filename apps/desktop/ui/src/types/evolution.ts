import type { JsonValue } from "./common";

export type EvolutionOpportunity = {
  id: string;
  category: string;
  project_id?: string;
  observation_kind: string;
  occurrence_count: number;
  distinct_runs: number;
  confidence: number;
  estimated_benefit?: { avoided_ms?: number; [key: string]: unknown };
  status: string;
  updated_at: number;
};

export interface EvolutionJobState {
  id: string;
  kind: string;
  proposalId: string;
  status: "running" | "completed" | "failed";
  stage: string;
  progressLog: string[];
  result?: Record<string, unknown> | null;
  error?: string | null;
  startedAt: number;
  finishedAt?: number | null;
}

export type EvolutionProposal = {
  id: string;
  opportunity_id?: string | null;
  target_kind: string;
  target_id?: string | null;
  baseline_revision?: number | null;
  candidate_revision?: number | null;
  hypothesis: string;
  proposed_change?: {
    title?: string;
    rule?: string;
    content?: string;
    auto_key?: string;
    scope?: { projectId?: string; scope?: string; [key: string]: unknown };
    project_scope_id?: string;
    config?: Record<string, unknown>;
    code_patch?: Record<string, unknown>;
    [key: string]: unknown;
  };
  risk: string;
  status: string;
  created_at: number;
  updated_at: number;
};

export type EvolutionExperiment = {
  id: string;
  proposal_id: string;
  status: string;
  baseline_fingerprint: string;
  evaluator_fingerprint: string;
  specification?: Record<string, unknown>;
  created_at: number;
  updated_at: number;
};

export type ActiveRevision = {
  target_kind: string;
  target_id: string;
  scope_kind: string;
  scope_id: string;
  active_revision: number;
  previous_revision?: number | null;
  generation: number;
  updated_at: number;
};

export type PromotionRecord = {
  id: string;
  target_kind: string;
  target_id: string;
  old_revision?: number | null;
  new_revision?: number | null;
  decision: string;
  approved_by?: string | null;
  created_at: number;
  rolled_back_at?: number | null;
  override_reason?: string | null;
  evidence_json?: { samples?: number; observation_kind?: string; [key: string]: unknown };
};

export type EvolutionSampleRecord = {
  id: string;
  experiment_id: string;
  fixture_id: string;
  variant_id: string;
  repetition: number;
  execution_success: boolean;
  checks_passed: boolean;
  task_success: boolean;
  duration_ms: number;
  metrics?: JsonValue;
  created_at: number;
};

export type EvolutionEffectivenessRow = {
  target_kind: string;
  target_id: string;
  title: string;
  observation_kind: string;
  promoted_at: number;
  rolled_back_at?: number | null;
  occurrences_before: number;
  occurrences_after: number;
  runs_before: number;
  runs_after: number;
  rate_before: number;
  rate_after: number;
  change_pct?: number | null;
  verdict: string;
  applied_count: number;
  confidence?: number | null;
  status?: string | null;
  rollback_recommended: boolean;
  applied_runs_after?: number;
  applied_occurrences_after?: number;
  applied_rate_after?: number | null;
};

export type EvolutionInsightFinding = {
  area: string;
  priority: string;
  title: string;
  evidence: string;
  suggestion: string;
  targetKind: string;
  targetId?: string | null;
  rule?: string | null;
  config?: Record<string, unknown> | null;
  scope?: "project" | "global";
};

export type EvolutionInsightsResult = {
  summary: string;
  findings: EvolutionInsightFinding[];
  analyzed: {
    runs: number;
    missions: number;
    observations: number;
    truncated: boolean;
    projectId?: string | null;
    scope?: string;
  };
  generatedAt: number;
};

export type EvolutionInsightApplyResult = {
  created: { index?: number; id: string; targetKind: string; targetId?: string | null; title: string }[];
  skipped: { index?: number; title: string; reason: string }[];
};

export type LabCandidate = {
  id: string;
  project_id?: string | null;
  base_snapshot_id: string;
  layer_id?: string | null;
  slot_path: string;
  status: string;
  manifest?: { build?: { exit_code?: number; sandboxed?: boolean }; [key: string]: unknown };
  created_at: number;
  updated_at: number;
};

export type RuntimeBundle = {
  id: string;
  candidate_id?: string | null;
  target_id: string;
  revision: number;
  label: string;
  version: string;
  manifest?: {
    slot_path?: string;
    desktop_ui?: { bundle_dir?: string; built?: boolean; files?: unknown[] };
    [key: string]: unknown;
  };
  manifest_hash: string;
  status: string;
  created_at: number;
  updated_at: number;
};
