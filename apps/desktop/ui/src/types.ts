export type Project = { id: string; name: string; root: string; updatedAt?: number };

export type RunRow = {
  id: string;
  projectId: string;
  project: string;
  status: string;
  strategy: string;
  request: string;
  createdAt: number;
};

export type ModelInfo = { provider: string; id: string; name: string };

export type ProviderInfo = {
  id: string;
  name: string;
  baseUrl: string;
  configured: boolean;
  modelCount: number;
};

export type UiSettings = {
  model: string;
  projectId: string | null;
  approvalPolicy: string;
  theme: string | null;
  teamMaxAgents: number;
  teamVerifyLevel: string;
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
};

export type Usage = {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
  total: number;
  costUsd: number;
};

export type LiveTool = {
  id: string;
  name: string;
  arg: string;
  state: string;
  durationMs: number;
};

export type PendingApproval = {
  id: string;
  tool: string;
  path: string;
  summary: string;
};

export type LiveRun = {
  running: boolean;
  status: string;
  text: string;
  tools: LiveTool[];
  error: string | null;
  usage: Usage;
  model: string;
  sessionId: string;
  threadId: string;
  startedAt: number;
  finishedAt: number | null;
  elapsedMs: number;
  pendingApproval: PendingApproval | null;
};

export type EventItem = { seq: number; type: string; createdAt: number };

export type ToolCallItem = {
  id: string;
  name: string;
  argSummary: string;
  args: any;
  success: boolean;
  durationMs: number;
  createdAt: number;
  output: string;
  diff: string;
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
  result: VerificationResultPayload;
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

export type TeamPlanTask = {
  id: string;
  objective: string;
  dependsOn: string[];
  skills: string[];
  kind: string;
  writeScope: string[];
  resources: string[];
  isolation: string;
  acceptanceIds: string[];
};

export type TeamPlan = {
  objective: string;
  acceptanceCriteria: { id: string; description: string }[];
  tasks: TeamPlanTask[];
};

export type TeamTaskState = {
  taskId: string;
  localId: string;
  objective: string;
  kind: string;
  dependsOn: string[];
  writeScope: string[];
  resources: string[];
  acceptanceIds?: string[];
  status: string;
  text: string;
  summary: string;
  error: string | null;
  startedAt: number | null;
  finishedAt: number | null;
  durationMs: number;
  usage: Usage;
  tools: LiveTool[];
  pendingApprovals: PendingApproval[];
};

export type TeamFailure = {
  localId?: string;
  taskId?: string;
  status?: string;
  error?: string;
};

export type TeamRunState = {
  runId: string;
  running: boolean;
  status: string;
  objective: string;
  plan: TeamPlan;
  maxAgents: number;
  verifyLevel: string | null;
  model: string;
  startedAt: number;
  finishedAt: number | null;
  elapsedMs: number;
  tasks: TeamTaskState[];
  verification: VerificationItem | null;
  failures: TeamFailure[];
  error: string | null;
};

export type RunDetail = {
  run: RunMeta | null;
  events: EventItem[];
  report: Report | null;
  toolCalls: ToolCallItem[];
  files: FileItem[];
  verification: VerificationItem[];
  plan: RunPlan | null;
  team: TeamRunState | null;
  attachments: AttachmentMeta[];
  transcript: string;
  threadId: string | null;
  usage: Usage | null;
  model: string;
};

export type UiTool = {
  key: string;
  name: string;
  arg: string;
  state: string;
  durationMs: number;
  output: string;
  diff: string;
  error: string;
};

export type ChatTurn = {
  id: string;
  prompt: string;
  runId: string | null;
  live: boolean;
  text: string;
  tools: UiTool[];
  running: boolean;
  status: string;
  error: string | null;
  usage: Usage | null;
  elapsedMs: number;
  files: FileItem[];
  diffs: string[];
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
};
