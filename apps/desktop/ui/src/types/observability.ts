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
