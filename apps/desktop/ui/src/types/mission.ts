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
  threadId?: string;
  runId?: string;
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
  threadId?: string;
  runId?: string;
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
