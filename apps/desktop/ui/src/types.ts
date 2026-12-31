import type { QueryMetadata, SymbolInfo } from "./api/generated";
export type { GraphSearchResponse, RunRequest } from "./api/generated";

/** Open JSON fields persisted by tools and mission commands. */
export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };

export type Project = { id: string; name: string; root: string; updatedAt?: number };

export type RunRow = {
  id: string;
  projectId: string;
  project: string;
  status: string;
  strategy: string;
  request: string;
  createdAt: number;
  updatedAt?: number;
  threadId?: string;
};

/** One conversation task: a thread grouping all runs created by follow-ups/retries. */
export type TaskRow = {
  id: string;
  title: string;
  projectId: string;
  project: string;
  status: string;
  strategy: string;
  createdAt: number;
  updatedAt: number;
  runIds: string[];
  latestRunId: string;
  runCount: number;
};

export type ModelInfo = { provider: string; id: string; name: string };

export type ProviderInfo = {
  id: string;
  name: string;
  baseUrl: string;
  api?: string;
  configured: boolean;
  modelCount: number;
};

export type ProviderInput = {
  id: string;
  name?: string;
  baseUrl: string;
  api?: string;
  apiKey?: string;
  clearApiKey?: boolean;
  models: (string | { id: string; name?: string })[];
};

export type ProviderActionResult = {
  ok: boolean;
  error?: string;
  message?: string;
  imported?: number;
  skipped?: number;
};

export type UiSettings = {
  model: string;
  projectId: string | null;
  theme: string | null;
  codeTheme?: string;
  language?: string;
  contextMode: boolean;
  showShortcutHints: boolean;
  thinkingLevel: string;
  sandboxTier: string;
  defaultApprovalPolicy: string;
  defaultMaxAgents: number;
  missionConfirmMode: string;
  onboardingDone: boolean;
  autoEvolve?: boolean;
};

export type AttachmentKind = "image" | "file";

export type AttachmentMeta = {
  name: string;
  kind: AttachmentKind;
  mimeType: string;
  size: number;
};

export type ChatAttachment = AttachmentMeta & {
  id: string;
  dataBase64: string;
  previewUrl?: string;
  previewText?: string;
  textChars?: number;
  textLines?: number;
};

/** A follow-up typed while a run is active; sent as the next turn once it finishes. */
export type QueuedFollowUp = {
  id: string;
  text: string;
  attachments: ChatAttachment[];
  skills?: string[];
};

export type Usage = {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
  total: number;
  costUsd: number;
};

/** Latest Pi `getContextUsage()` payload: tokens/percent are null right after compaction. */
export type ContextUsage = {
  tokens: number | null;
  contextWindow: number;
  percent: number | null;
};

export type LiveTool = {
  id: string;
  name: string;
  arg: string;
  state: string;
  durationMs: number;
  output?: string;
  error?: string;
  diff?: string;
  path?: string;
};

/** Chronological piece of one assistant turn: reply text, reasoning, a tool call, or compaction. */
export type TurnSegment =
  | { type: "text"; text: string }
  | { type: "thinking"; text: string }
  | { type: "tool"; toolCallId?: string | null; name?: string; arg?: string; state?: string; durationMs?: number }
  | {
      type: "compaction";
      reason?: string;
      tokensBefore?: number;
      summary?: string;
      aborted?: boolean;
      errorMessage?: string | null;
      done?: boolean;
    };

export type PendingApproval = {
  id: string;
  tool: string;
  path: string;
  summary: string;
  detail?: string;
};

export type PendingQuestion = {
  id: string;
  question: string;
  options: string[];
  allowFreeText: boolean;
};

export type PendingPlan = {
  id: string;
  plan: {
    objective?: string;
    acceptanceCriteria?: { id: string; description: string }[];
    tasks?: {
      localId?: string;
      objective?: string;
      dependsOn?: string[];
      writeScope?: string[];
      kind?: string;
    }[];
  };
};

export type LiveRun = {
  running: boolean;
  revision?: number;
  saveFailed?: boolean;
  status: string;
  text: string;
  segments?: TurnSegment[];
  tools: LiveTool[];
  error: string | null;
  usage: Usage;
  contextUsage?: ContextUsage | null;
  model: string;
  sessionId: string;
  threadId: string;
  startedAt: number;
  finishedAt: number | null;
  elapsedMs: number;
  pendingApproval: PendingApproval | null;
  pendingQuestion?: PendingQuestion | null;
  pendingPlan?: PendingPlan | null;
};

export type LiveSnapshot = {
  runs: Record<string, LiveRun>;
  /** Elapsed milliseconds for running snapshots already held by the caller. */
  unchanged?: Record<string, number>;
};

export type EventItem = { seq: number; type: string; createdAt: number };

export type ToolCallItem = {
  id: string;
  toolCallId?: string | null;
  name: string;
  argSummary: string;
  args: JsonValue;
  success: boolean;
  durationMs: number;
  createdAt: number;
  output: string;
  diff: string;
  diffTruncated?: boolean;
  path: string | null;
  error: string;
};

export type FileItem = { path: string; tool: string };

export type CheckItem = {
  check_id: string;
  kind: string;
  outcome: string;
  duration_ms: number;
  exit_code?: number | null;
  stdout_tail?: string;
  stderr_tail?: string;
  error?: string | null;
};

export type VerificationResultPayload = {
  outcome?: string;
  executed_level?: string;
  duration_ms?: number;
  cached?: boolean;
  deduplicated?: boolean;
  checks?: CheckItem[];
  missing_checks?: string[];
};

export type VerificationItem = {
  outcome: string;
  level: string;
  result: VerificationResultPayload | null;
};

export type Report = {
  wall_time_ms: number;
  span_count: number;
  tool_calls: number;
  failed_tool_calls: number;
  files_changed: number;
  duplicate_file_reads: number;
  edit_conflicts: number;
  verification_outcomes: string[];
};

export type RunMeta = {
  id: string;
  projectId?: string;
  request?: string;
  status: string;
  strategy: string;
  createdAt?: number;
  updatedAt?: number;
  threadId?: string | null;
  transcriptError?: string | null;
  model?: string;
};

export type PlanTask = {
  localId?: string;
  objective?: string;
  dependsOn?: string[];
  writeScope?: string[];
  skills?: string[];
  acceptanceIds?: string[];
};

export type RunPlan = {
  revision: number;
  plan: {
    objective?: string;
    acceptanceCriteria?: { id: string; description: string }[];
    tasks?: PlanTask[];
  } | null;
};

export type MissionEventItem = {
  seq: number;
  missionId?: string;
  ts: number;
  actor: string;
  type: string;
  payload: Record<string, unknown>;
  idemKey?: string | null;
};

/** What a running mission needs from the user; absent while it is just working. */
export type MissionAttention = "approval" | "failure";

export type MissionSummary = {
  attention?: MissionAttention | null;
  id: string;
  projectId: string;
  parentId?: string | null;
  title: string;
  objective: string;
  pipeline: string;
  autonomy: number;
  status: string;
  pauseReason?: string | null;
  priority?: number;
  createdAt: number;
  updatedAt: number;
  finishedAt?: number | null;
};

export type MissionStage = {
  id: string;
  kind: string;
  seq: number;
  status: string;
  iteration: number;
  checkpoint: string | null;
};

export type MissionGate = {
  id: string;
  stageId: string;
  seq: number;
  kind: string;
  name: string;
  status: string;
  attempt: number;
  result: unknown;
  decidedBy: string | null;
};

export type MissionInboxItem = {
  id: string;
  kind: string;
  blocking: boolean;
  payload: unknown;
  status: string;
  answer: unknown;
  createdAt: number;
  answeredAt: number | null;
  /** Set on open failure items: what the user can do besides stopping the mission. */
  actions?: ("retry" | "skip")[];
};

export type MissionTaskCard = {
  id: string;
  objective: string;
  kind: string;
  acIds: string[];
  dependsOn: string[];
  readScope: string[];
  writeScope: string[];
  contracts: Record<string, unknown> | null;
  risk: string;
  verifyLevel: number;
  profile: string;
  est: Record<string, unknown> | null;
};

export type MissionTask = {
  id: string;
  planVersion: number;
  card: MissionTaskCard;
  status: string;
  risk: string;
  verifyLevel: number;
  attempts: number;
  branch: string | null;
  est: Record<string, unknown> | null;
};

export type MissionAttemptVerificationCheck = {
  id: string;
  command: string;
  kind: string;
  outcome: string;
  exitCode?: number | null;
  durationMs: number;
};

export type MissionAttemptVerification = {
  level: string;
  passed: boolean;
  skipped: boolean;
  outcome: string;
  durationMs: number;
  summary: string;
  checks?: MissionAttemptVerificationCheck[];
};

export type MissionAttempt = {
  mergeId?: string | null;
  steered?: string[];
  takeoverSummary?: string | null;
  verification?: MissionAttemptVerification | null;
  id: string;
  taskId: string | null;
  stageId: string | null;
  role: string;
  profile: string;
  model: string | null;
  variant: string | null;
  status: string;
  runId: string | null;
  tokens: number;
  cost: number;
  reservedTokens?: number;
  reservedCostUsd?: number;
  changedFiles?: string[];
  summary?: string;
  reason?: string | null;
  startedAt?: number | null;
  endedAt?: number | null;
};

export type MissionBudgetLedger = {
  reservedTokens: number;
  spentTokens: number;
  reservedCostUsd: number;
  spentCostUsd: number;
  maxTokens?: number | null;
  maxCostUsd?: number | null;
};

export type MissionBlackboardEntry = {
  id: string;
  kind: string;
  key: string;
  version: number;
  status: string;
  value: unknown;
  author: string;
  evidence: string[];
  ts: number;
  supersededBy?: string | null;
};

export type MissionPlanProposalState = {
  id: string;
  proposal: {
    kind: string;
    target?: string | null;
    reason: string;
    tasks: MissionTaskCard[];
    supersede: string[];
    scope?: string[] | null;
    dependsOn?: string[] | null;
  };
  status: string;
  createdAt: number;
  feedback?: string | null;
};

export type MissionMessageItem = { role: string; text: string; ts: number };

export type MissionTraceItem = {
  id: number;
  attemptId: string;
  ts: number;
  kind: string;
  tool?: string | null;
  text: string;
};

export type MissionTriageRecord = {
  id: string;
  taskId?: string | null;
  attemptId?: string | null;
  category: string;
  confidence: number;
  action: string;
  signature: string;
  repro?: string | null;
  createdAt: number;
};

export type MissionTournamentVariant = { attemptId: string; label: string; model?: string | null; strategy?: string | null };
export type MissionTournament = {
  id: string; taskId: string; mode: string; variants: MissionTournamentVariant[]; status: string;
  ranking?: string[]; winnerAttemptId?: string | null; rationale?: string | null; createdAt: number;
};
export type MissionFinding = {
  id: string; source: string; category: string; severity: string; target?: string | null;
  message: string; evidence?: string | null; status: string; createdAt: number;
};
export type MissionRegressionTest = {
  id: string; attackId?: string | null; taskId?: string | null; kind: string; repro?: string | null; createdAt: number;
};
export type MissionDetail = {
  attention?: MissionAttention | null;
  id: string;
  projectId: string;
  parentId: string | null;
  forkSeq: number | null;
  title: string;
  objective: string;
  pipeline: string;
  autonomy: number;
  status: string;
  pauseReason: string | null;
  priority: number;
  policy: Record<string, unknown>;
  budget: Record<string, unknown>;
  playbookId: string | null;
  triggerId: string | null;
  stages: MissionStage[];
  tasks: MissionTask[];
  attempts: MissionAttempt[];
  gates: MissionGate[];
  inbox: MissionInboxItem[];
  messages?: MissionMessageItem[];
  createdAt: number;
  updatedAt: number;
  finishedAt: number | null;
  lastSeq: number;
  eventCount: number;
  blockingInbox?: number;
  pendingFollowup?: string | null;
  activeStageId?: string | null;
  budgetLedger?: MissionBudgetLedger;
  planVersion?: number;
  blackboard?: MissionBlackboardEntry[];
  forkVariant?: string | null;
  forkReason?: string | null;
  tournaments?: MissionTournament[];
  findings?: MissionFinding[];
  regressionTests?: MissionRegressionTest[];
  planProposals?: MissionPlanProposalState[];
  triage?: MissionTriageRecord[];
};

export type RunDetail = {
  run: RunMeta | null;
  events: EventItem[];
  report: Report | null;
  toolCalls: ToolCallItem[];
  files: FileItem[];
  verification: VerificationItem[];
  plan: RunPlan | null;
  attachments: AttachmentMeta[];
  transcript: string;
  segments?: TurnSegment[];
  threadId: string | null;
  usage: Usage | null;
  contextUsage?: ContextUsage | null;
  model: string;
  modelRef?: { provider: string; id: string } | null;
  skills?: string[];
  selectedSkills?: string[];
  thinkingLevel?: string;
  approvalPolicy?: string;
  agentId?: string | null;
};

export type AgentInfo = {
  id: string;
  alias: string;
  name: string;
  description: string;
  instructions: string;
  skills: string[];
  tools: string[];
  builtin: boolean;
  revision: number;
};

export type UiTool = {
  key: string;
  name: string;
  arg: string;
  path: string;
  state: string;
  durationMs: number;
  output: string;
  diff: string;
  diffTruncated?: boolean;
  error: string;
};

export type ChangeItem = { path: string; diff: string; tool: string; diffTruncated?: boolean };

export type RunHunk = {
  index: number;
  header: string;
  text: string;
  oldStart: number;
  oldLines: number;
  newStart: number;
  newLines: number;
};

export type RunHunksResponse = { path: string; existed: boolean; hunks: RunHunk[] };

export type RunHunkState = {
  loading: boolean;
  available: boolean;
  hunks: RunHunk[];
  error: string;
};

export type RunStep = { step: number; path: string; existed: boolean; tool: string };

export type RunStepsResponse = { steps: RunStep[] };

export type RollbackStepResponse = {
  ok: boolean;
  step: number;
  steps: number;
  restored: number;
  clearedPaths: string[];
};

/** Display block of an assistant turn, in chronological order (adjacent tools share one trace). */
export type ChatBlock =
  | { kind: "text"; text: string }
  | { kind: "thinking"; text: string }
  | { kind: "tools"; tools: UiTool[] }
  | {
      kind: "compaction";
      reason: string;
      tokensBefore: number;
      summary: string;
      aborted: boolean;
      errorMessage: string;
      pending: boolean;
    };

export type ChatTurn = {
  id: string;
  prompt: string;
  runId: string | null;
  live: boolean;
  text: string;
  tools: UiTool[];
  blocks: ChatBlock[];
  running: boolean;
  status: string;
  error: string | null;
  usage: Usage | null;
  elapsedMs: number;
  files: FileItem[];
  changes: ChangeItem[];
  skills?: string[];
  verification: VerificationItem | null;
  report: Report | null;
  plan: RunPlan | null;
  pendingApproval: PendingApproval | null;
  attachments: AttachmentMeta[];
};

export type KnowledgeItem = {
  id: string;
  projectId: string | null;
  kind: string;
  title: string;
  content: string;
  source: string | null;
  enabled: boolean;
  appliedCount: number;
  lastAppliedAt: number | null;
  citedCount?: number;
  createdAt: number;
  updatedAt: number;
};

export type ExperienceItem = {
  id: string;
  title: string;
  rule: string;
  status: string;
  occurrences: number;
  confidence: number;
  createdAt: number;
  lastAppliedAt?: number | null;
  appliedCount?: number;
  citedCount?: number;
  policy?: "auto" | "pinned" | "muted";
  injected?: boolean;
  projectId?: string | null;
  scope?: "project" | "global";
};

export type MemoryPlaybook = {
  revision: number;
  content: string;
  sourceIds?: string[];
  updatedAt: number;
};

export type MemoryInstruction = {
  name: string;
  totalChars: number;
  injectedChars: number;
  truncated: boolean;
  mode?: "full" | "head_tail" | "index_recent";
  indexedEntries?: number;
  recentEntries?: number;
  injectedContent: string;
};

export type ContextManifestEntry = { kind: string; id: string; tokens: number };

export type ContextManifest = {
  runId?: string | null;
  createdAt?: number | null;
  source?: string;
  budget?: number;
  usedTokens?: number;
  items?: ContextManifestEntry[];
  dropped?: ContextManifestEntry[];
};

export type FabricSnapshot = {
  id: string;
  project_id: string;
  root_tree: string;
  parent?: string | null;
  source: string;
  metadata?: {
    file_count?: number;
    skipped_large?: string[];
    skipped_unreadable?: string[];
    skipped_non_utf8?: number;
  };
  created_at: number;
};

export type WorkspaceLayer = {
  id: string;
  project_id: string;
  base_snapshot: string;
  root_tree?: string | null;
  overlay: Record<string,
    | { kind: "file"; content: string; size: number; mode: number }
    | { kind: "deleted" }
    | { kind: "symlink"; target: string }
  >;
  owner?: string | null;
  status: string;
  revision: number;
  created_at: number;
  updated_at: number;
};

export type SnapshotChangeItem = {
  path: string;
  kind: string;
  before?: string | null;
  after?: string | null;
  before_size?: number | null;
  after_size?: number | null;
};

export type LayerDiffResponse = {
  layer: WorkspaceLayer;
  diff: { from: string; to: string; changes: SnapshotChangeItem[]; fingerprint: string };
};

export type CodeSymbol = SymbolInfo;

export type GraphReference = {
  path: string;
  line: number;
  snippet?: string;
  relation?: string;
};

export type GraphContextItem = {
  symbol: CodeSymbol;
  signature: string;
  definition?: string;
  contracts?: string[];
  related_symbols?: string[];
  consumers?: GraphReference[];
  dependencies?: GraphReference[];
  tests?: GraphReference[];
  freshness: string;
  truncated?: boolean;
};

export type GraphContextResponse = {
  context: {
    metadata: QueryMetadata;
    results: GraphContextItem[];
    symbols_not_found: string[];
    truncated: boolean;
  };
};

export type GraphImpactedFile = { path: string; distance: number; reason: string };

export type GraphImpactReport = {
  symbol: CodeSymbol;
  affected_files: GraphImpactedFile[];
  tests: string[];
  total_files: number;
  truncated: boolean;
  freshness: string;
};

export type GraphImpactResponse = { report: GraphImpactReport };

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

export type GitFileStatus = {
  path: string;
  oldPath: string | null;
  index: string;
  worktree: string;
  status: string;
  staged: boolean;
  unstaged: boolean;
  untracked: boolean;
};

export type GitStatus = {
  branch: string;
  upstream: string;
  ahead: number;
  behind: number;
  files: GitFileStatus[];
  truncated: boolean;
};

export type GitDiff = {
  path: string;
  staged: string;
  unstaged: string;
  untracked: boolean;
  truncated: boolean;
};

export type GitBranch = {
  name: string;
  upstream: string;
  shortSha: string;
  subject: string;
  time: number;
  isCurrent: boolean;
};

export type GitBranches = {
  current: string;
  branches: GitBranch[];
};

export type GitCommit = {
  sha: string;
  shortSha: string;
  author: string;
  time: number;
  subject: string;
  refs: string;
};

export type GitLog = {
  commits: GitCommit[];
};

export type GitCommitFile = {
  path: string;
  additions: number | null;
  deletions: number | null;
};

export type GitCommitDetail = {
  sha: string;
  shortSha: string;
  author: string;
  email: string;
  time: number;
  subject: string;
  body: string;
  files: GitCommitFile[];
  diff: string;
  truncated: boolean;
};

export type GitSyncOp = "fetch" | "pull" | "push";

export type GitSyncResult = {
  ok: boolean;
  op: string;
  output: string;
};

export type GitReviewSeverity = "high" | "medium" | "low";

export type GitReviewIssue = {
  severity: GitReviewSeverity;
  path: string;
  line: number | null;
  title: string;
  detail: string;
};

export type GitAiReview = {
  summary: string;
  issues: GitReviewIssue[];
  truncated: boolean;
};

export type McpServerInfo = {
  name: string;
  command: string;
  args: string[];
  envKeys?: string[];
  enabled?: boolean;
  source?: "global" | "project";
  file?: string;
};

export type ApprovalOverviewThread = {
  threadId: string;
  title: string;
  project: string;
  commandPrefixes: string[];
  actions: string[];
  count: number;
};

export type ApprovalOverview = {
  threads: ApprovalOverviewThread[];
  totalRules: number;
};

export type ContextIndexStats = {
  hasProject: boolean;
  projectName: string | null;
  root: string | null;
  sourceCount: number;
  chunkCount: number;
  indexedBytes: number;
  returnedBytes: number;
  purgedSources?: number;
};

export type SystemInfo = {
  dataDir: string;
  piDir: string;
  uiSettingsPath: string;
  mcpGlobalPath: string;
  dbBytes: number;
  dirSizes: Record<string, number>;
  runtimeDir: string;
  piRuntimeOk: boolean;
  piRuntimePath: string;
  nodeOk: boolean;
  nodeDetail: string;
  layerfsOk: boolean;
  layerfsDetail: string;
  modelCount: number;
  providerCount: number;
  configuredProviderCount: number;
  modelConfigError: string | null;
};

export type SkillInfo = {
  id: string;
  version: string;
  description: string;
  content: string;
  phases: string[];
  requiresTools: string[];
  maxContextTokens: number;
  manual: boolean;
  builtin: boolean;
  source: "builtin" | "overlay";
};

export type SkillInput = {
  id: string;
  description: string;
  content: string;
  phases: string[];
  requiresTools?: string[];
  maxContextTokens?: number;
  manual?: boolean;
};

export type MentionFile = { path: string };

export type MentionSymbol = {
  name: string;
  path: string;
  line: number;
  kind: string;
  signature?: string;
};

export type MentionResults = {
  query: string;
  files: MentionFile[];
  symbols: MentionSymbol[];
};

export type OutputBreakdown = {
  toolCallTokens: number;
  codeTokens: number;
  explanationTokens: number;
  otherTokens: number;
};

export type ObservabilityRun = {
  runId: string;
  projectId: string;
  project: string;
  request: string;
  status: string;
  createdAt: number;
  updatedAt: number;
  model: string;
  modelRef: { provider: string; id: string } | null;
  agentId: string | null;
  wallMs: number;
  modelRequests: number;
  modelInferenceWallMs: number;
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens: number;
  cacheWriteTokens: number;
  reasoningTokens: number;
  cacheHitRate: number;
  costUsd: number;
  toolCalls: number;
  failedToolCalls: number;
  duplicateFileReads: number;
  duplicateCommands: number;
  editConflicts: number;
  filesChanged: number;
  resourceWaitMs: number;
  verificationOutcomes: string[];
  outputBreakdown: OutputBreakdown;
};

export type ObservabilityRequest = {
  requestId: string | null;
  model: string | null;
  startedAtMs: number;
  totalMs: number;
  firstTokenMs: number | null;
  generationMs: number | null;
  inputTokens: number | null;
  outputTokens: number | null;
  cacheReadTokens: number | null;
  cacheWriteTokens: number | null;
  reasoningTokens: number | null;
  toolCallCount: number | null;
  stopReason: string | null;
  outputBreakdown: OutputBreakdown | null;
};

export type ObservabilitySummary = {
  runs: number;
  costUsd: number;
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens: number;
  cacheWriteTokens: number;
  reasoningTokens: number;
  totalTokens: number;
  cacheHitRate: number;
  modelRequests: number;
  modelInferenceWallMs: number;
  toolCalls: number;
  failedToolCalls: number;
  duplicateFileReads: number;
  duplicateCommands: number;
  editConflicts: number;
  filesChanged: number;
  resourceWaitMs: number;
};

export type ObservabilityResponse = {
  summary: ObservabilitySummary;
  runs: ObservabilityRun[];
  selectedRunId: string | null;
  requests: ObservabilityRequest[];
};

export type ApprovalRules = {
  commandPrefixes: string[];
  actions: string[];
};

export type ExportResult = {
  taskId: string;
  format: "markdown" | "json";
  filename: string;
  content: string;
  path: string | null;
};
