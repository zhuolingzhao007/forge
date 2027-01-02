import type { McpImportConfig } from "../lib/settings";
import type {
  ApprovalOverview, ContextIndexStats, McpServerInfo, ModelInfo, ProviderInfo, ProviderInput,
  PluginInfo, SkillInfo, SkillInput, SystemInfo, UiSettings,
} from "../types";
import type { Query, Route, Success } from "./routes";

export type Catalog = {
  models: ModelInfo[];
  providers: ProviderInfo[];
  piDir: string;
  modelConfigError: string | null;
};
export type SettingsRequest = Partial<UiSettings> & { provider?: ProviderInput; deleteProvider?: string };
export type SettingsResponse = Catalog & { settings: UiSettings };
export type ApprovalMutation =
  | { clearAll: true }
  | { threadId: string; clearThread: true }
  | { threadId: string; removeCommand: string }
  | { threadId: string; removeAction: string };

export type McpLocation = { scope: "global" } | { scope: "project"; workspace: string };
type McpSelection = McpLocation & { name: string };
type McpCommand = {
  command: string;
  args: string[];
  env?: Record<string, string>;
};
export type McpDraft = McpLocation & McpCommand & { useSavedEnvFor?: string };
export type McpSaveRequest = McpLocation & McpCommand & {
  name: string;
  enabled: boolean;
  preserveEnv?: boolean;
};

export type SettingsRoutes = {
  "/settings": Route<SettingsRequest, SettingsResponse>;
  "/settings/system-info": Query<SystemInfo>;
  "/providers/import": Query<Catalog & { imported: number; skipped: number }, { merge?: boolean }>;
  "/mcp/servers": Query<{ servers: McpServerInfo[] }, { workspace?: string }>;
  "/mcp/save": Route<McpSaveRequest, Success & { file: string }>;
  "/mcp/delete": Route<McpSelection, Success & { deleted: boolean }>;
  "/mcp/toggle": Route<McpSelection & { enabled: boolean }, Success>;
  "/mcp/test": Route<McpSelection | McpDraft, Success & { toolCount: number; tools: string[]; error?: string }>;
  "/mcp/import": Route<
    McpLocation & { config: McpImportConfig | string; overwrite: boolean },
    Success & { imported: string[]; skipped: string[] }
  >;
  "/approvals/overview": Query<ApprovalOverview, ApprovalMutation | Record<string, never>>;
  "/context/index-stats": Query<ContextIndexStats & Success, { projectId?: string; purge?: boolean }>;
  "/skills": Query<{ skills: SkillInfo[] }>;
  "/skills/save": Route<SkillInput, Success & { skill: SkillInfo }>;
  "/skills/delete": Route<{ id: string }, Success & { id: string; restoredBuiltin: boolean }>;
  "/plugins": Query<{ plugins: PluginInfo[]; errors: string[] }>;
  "/plugins/set": Route<{ id: string; enabled: boolean }, { plugins: PluginInfo[]; errors: string[] }>;
  "/plugins/config": Route<{ id: string; key: string; value: unknown }, { plugins: PluginInfo[]; errors: string[] }>;
};
