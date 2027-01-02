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
  projectId: string | null; scope?: "minimal" | "team" | "full";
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

export type ApprovalRules = {
  commandPrefixes: string[];
  actions: string[];
};
