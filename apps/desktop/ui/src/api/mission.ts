import type { ConfirmMode } from "../lib/timeline";
import type {
  AttachmentMeta, JsonValue, MissionDetail, MissionEventItem, MissionSummary, MissionTaskCard,
  MissionTournamentVariant, MissionTraceItem, ToolCallItem,
} from "../types";
import type {
  MissionDetailRequest, MissionEventsRequest, MissionListRequest, MissionTraceRequest,
} from "./generated";
import type { Query, Route, Success } from "./routes";

type MissionResult = { mission: MissionDetail };
type MissionId = { id: string };
type Attempt = { attemptId: string };
type Command<Fields = object> = Route<MissionId & Fields, MissionResult>;
type GenerationSettings = { model?: string; thinkingLevel?: string; approvalPolicy?: string };
type MissionPolicy = GenerationSettings & {
  agent?: string;
  teamTemplateId?: string;
  confirmMode?: ConfirmMode;
  maxAgents?: number;
  attachments?: (AttachmentMeta & { text: string })[];
};
type MissionBudget = { costUsd?: number; wallSecs?: number; attemptsPerTask?: number; tokens?: number };
type MissionCreate = {
  projectId: string;
  objective: string;
  title?: string;
  pipeline?: string;
  autonomy?: number;
  confirmMode?: ConfirmMode;
  policy?: MissionPolicy;
  budget?: MissionBudget;
};

type TaskInput = Pick<MissionTaskCard, "id" | "objective"> & Partial<MissionTaskCard>;
type ProposalInput = {
  kind?: string;
  target?: string;
  reason?: string;
  tasks?: TaskInput[];
  supersede?: string[];
  scope?: string[];
  dependsOn?: string[];
};
type ReviewInput = {
  checksCompleted?: string[];
  findings?: { severity?: string; status?: string; message?: string }[];
  escalations?: { blocking?: boolean; message?: string }[];
};
type AttackReport = {
  id: string;
  kind: string;
  outcome: string;
  targetAc?: string;
  message?: string;
  repro?: string;
};
type TriggerSpec = {
  source?: "ci_failed" | "issue_opened" | "cron" | "file_change" | "manual_api";
  pipeline: string;
  objectiveTemplate: string;
  autonomy?: number;
  policy?: MissionPolicy;
  budget?: MissionBudget;
  rateLimitPerHour?: number;
  rateLimitPerDay?: number;
};
type ProjectRecord = { id: string; projectId: string; name: string; createdAt: number; updatedAt: number };
type Trigger = ProjectRecord & {
  spec: TriggerSpec;
  enabled: boolean;
  failStreak: number;
  lastFiredAt: number | null;
  lastDedupeKey: string | null;
  fireCount: number;
};
type Playbook = ProjectRecord & {
  pipeline: string;
  skeleton: Omit<MissionCreate, "projectId"> & { tasks: TaskInput[] };
  tags: string[];
  uses: number;
  success: number;
  version: number;
};
type Calibration = {
  bucket: string;
  updatedAt: number;
  n: number;
  p50Min?: number;
  p80Min?: number;
  p50Tokens?: number;
  retryRate?: number;
};
type ComparisonDelta = { planVersion: number; tasks: number; spentCostUsd: number };
type Comparison = ComparisonDelta & {
  id: string;
  status: string;
  mergedTasks: number;
  attempts: number;
  findings: number;
  regressionTests: number;
};

export type MissionRoutes = {
  "/mission/list": Query<{ missions: MissionSummary[] }, MissionListRequest>;
  "/mission/detail": Route<MissionDetailRequest, { changed: false; lastSeq: number } | ({ changed?: true } & MissionResult)>;
  "/mission/events": Route<MissionEventsRequest, { events: MissionEventItem[] }>;
  "/mission/trace": Route<MissionTraceRequest, { trace: MissionTraceItem[] }>;
  "/mission/create": Route<MissionCreate, MissionResult>;
  "/mission/advise": Route<
    { objective: string },
    { advice: { pipeline: string; autonomy: number; budget: MissionBudget; reasons: string[]; advisoryOnly: boolean } }
  >;
  "/mission/start": Command;
  "/mission/pause": Command<{ reason?: string }>;
  "/mission/resume": Command;
  "/mission/cancel": Command<{ reason?: string }>;
  "/mission/archive": Route<MissionId, Success>;
  "/mission/delete": Route<MissionId, Success & { deleted: boolean }>;
  "/mission/confirm-mode": Command<{ mode: ConfirmMode }>;
  "/mission/message": Command<GenerationSettings & { text: string; toSlot?: string; fromSlot?: string }>;
  "/mission/answer": Command<{ itemId: string; answer: JsonValue }>;
  "/mission/inbox/answer": Command<{
    inboxId: string;
    decision: "pass" | "fail" | "allow" | "deny" | "retry" | "skip";
    feedback?: string;
    operationId?: string;
    decidedBy?: string;
  }>;
  "/mission/rollback": Command<{ targetStageId: string; reason?: string }>;
  "/mission/fork": Command<{ atStageId?: string; variant?: string; reason?: string }>;
  "/mission/fork/adopt": Command;
  "/mission/compare": Route<
    { parentId: string; childId: string },
    { parent: Comparison; child: Comparison; delta: ComparisonDelta }
  >;
  "/mission/tasks/add": Command<{ planVersion?: number; tasks: TaskInput[] }>;
  "/mission/attempt/tools": Route<{ missionId: string } & Attempt, { tools: ToolCallItem[] }>;
  "/mission/attempt/start": Command<Attempt & { runId?: string; snapStart?: string }>;
  "/mission/attempt/submit": Command<Attempt & { changedFiles?: string[]; summary?: string; tokens?: number; costUsd?: number }>;
  "/mission/attempt/accept": Command<Attempt>;
  "/mission/attempt/reject": Command<Attempt & { reason?: string }>;
  "/mission/attempt/fail": Command<Attempt & { reason?: string }>;
  "/mission/attempt/steer": Command<Attempt & { message: string }>;
  "/mission/attempt/takeover": Command<Attempt>;
  "/mission/attempt/handback": Command<Attempt & { summary?: string }>;
  "/mission/blackboard/post": Command<{
    kind: string; key: string; value: JsonValue; author?: string; evidence?: string[]; expectedVersion?: number;
  }>;
  "/mission/plan/change": Command<{ proposal: ProposalInput }>;
  "/mission/gate": Command<{ gateId: string; decision?: string; decidedBy?: string; result?: JsonValue }>;
  "/mission/review": Command<{ gateId: string; review: ReviewInput; decidedBy?: string }>;
  "/mission/tournament/start": Command<{
    taskId: string; mode?: string; variants: Omit<MissionTournamentVariant, "attemptId">[];
  }>;
  "/mission/tournament/judge": Command<{ tournamentId: string; ranking: string[]; rationale?: string }>;
  "/mission/redteam/report": Command<{ gateId: string } & ({ report: { attacks: AttackReport[] } } | { attacks: AttackReport[] })>;
  "/mission/trigger/list": Query<{ triggers: Trigger[] }, { projectId?: string }>;
  "/mission/trigger/save": Route<{ projectId: string; name: string; spec: TriggerSpec; id?: string }, { trigger: Trigger }>;
  "/mission/trigger/toggle": Route<{ id: string; enabled: boolean }, { trigger: Trigger }>;
  "/mission/trigger/fire": Route<
    { id: string; dedupeKey?: string; params?: Record<string, JsonValue> },
    { skipped: true; reason: "duplicate"; dedupeKey: string } | ({ skipped: false; triggerId: string } & MissionResult)
  >;
  "/mission/playbook/list": Query<{ playbooks: Playbook[] }, { projectId?: string }>;
  "/mission/playbook/save": Route<{ missionId: string; name: string; tags?: string[] }, { playbook: Playbook }>;
  "/mission/playbook/apply": Route<{ playbookId: string; projectId?: string; objective?: string }, MissionResult>;
  "/mission/calibration/list": Query<{ calibration: Calibration[] }>;
};
