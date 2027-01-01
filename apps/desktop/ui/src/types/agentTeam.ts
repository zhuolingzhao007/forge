export type RoleWriteModeValue = "readOnly" | "taskScope" | "workspace" | "land";
export type RoleOutputKindValue = "patch" | "report" | "spec" | "triage" | "review";

export type RoleInfo = {
  id: string;
  alias: string;
  name: string;
  description: string;
  role: string | null;
  avatar: string | null;
  instructions: string;
  model: { provider: string; id: string } | null;
  thinkingLevel: string | null;
  skills: string[];
  tools: string[];
  roleWrite: RoleWriteModeValue | null;
  outputKind: RoleOutputKindValue | null;
  canDelegate: boolean;
  builtin: boolean;
  revision: number;
  archived: boolean;
};

export type RoleSaveInput = {
  id?: string | null;
  name: string;
  description?: string;
  role?: string | null;
  avatar?: string | null;
  instructions: string;
  model?: { provider: string; id: string } | null;
  thinkingLevel?: string | null;
  skills?: string[] | null;
  tools?: string[] | null;
  roleWrite?: RoleWriteModeValue | null;
  outputKind?: RoleOutputKindValue | null;
  canDelegate?: boolean | null;
  baseRevision?: number | null;
};

export type AgentLane = {
  id: string;
  projectId: string;
  agentId: string;
  title: string;
  threadId: string;
  createdAt: number;
  updatedAt: number;
};
