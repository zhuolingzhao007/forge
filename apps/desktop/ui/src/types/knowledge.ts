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
