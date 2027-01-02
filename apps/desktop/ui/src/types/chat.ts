import type { JsonValue } from "./common";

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
  executionMode?: "auto" | "single";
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
    delegates?: boolean;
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
  missionId?: string | null;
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
  missionId?: string | null;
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
  delegated?: boolean;
  revision: number;
  plan: {
    objective?: string;
    acceptanceCriteria?: { id: string; description: string }[];
    tasks?: PlanTask[];
  } | null;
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
  missionId?: string | null;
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

export type ExportResult = {
  taskId: string;
  format: "markdown" | "json";
  filename: string;
  content: string;
  path: string | null;
};
