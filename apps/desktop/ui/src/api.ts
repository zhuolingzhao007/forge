import { ForgeApi } from "ui-native";
import type { EngineeringRoutes } from "./api/engineering";
import type { EvolutionRoutes } from "./api/evolution";
import type {
  AnswerRequest, ApproveRequest, LiveQuery, PlanDecisionRequest, RunIdRequest, RunRequest, RunResponse,
  ProjectAnalysis, ProjectAnalyzeRequest, ProjectOverview, ProjectPrepareRequest, ProjectRebindRequest,
  ProjectRemoveRequest, ProjectRemoveResult,
  ProjectRuleApplyRequest, ProjectRulePreview, ProjectRuleRequest, ProjectStatusRequest,
  SyncWaitRequest, SyncWaitResponse,
} from "./api/generated";
import type { MissionRoutes } from "./api/mission";
import type { AgentTeamRoutes } from "./api/agentTeam";
import type { OrgTeamRoutes } from "./api/orgTeam";
import type { Query, Route, Success } from "./api/routes";
import type { Catalog, SettingsRoutes } from "./api/settings";
import type { FileIconPack } from "./lib/fileIcons";
import type {
  AgentInfo, ApprovalRules, ContextManifest, ContextUsage, EvolutionProposal, ExperienceItem, ExportResult,
  KnowledgeItem, LiveRun, LiveSnapshot, MemoryInstruction, MemoryPlaybook, MentionResults, MissionSummary,
  ObservabilityResponse, Project, RollbackStepResponse, RunDetail, RunHunksResponse, RunRow, RunStepsResponse,
  TaskRow, ToolCallItem, UiSettings, VerificationResultPayload,
} from "./types";

export type ProjectLists = { projects: Project[]; runs: RunRow[] };
export type Bootstrap = ProjectLists & Catalog & {
  appVersion: string;
  dataDir: string;
  legacyPiDir: string;
  settings: UiSettings;
  missions: MissionSummary[];
  live: Record<string, LiveRun>;
};

type TaskSummary =
  | ({ kind: "chat" } & Omit<TaskRow, "runIds">)
  | ({ kind: "mission"; project: null } & Pick<MissionSummary,
    "id" | "projectId" | "title" | "objective" | "status" | "pipeline" | "autonomy" | "createdAt" | "updatedAt"
  >);

type KnowledgeInput = { project_id: string | null; kind: string; title: string; content: string };
type KnowledgeResult = {
  items: KnowledgeItem[];
  experiences: ExperienceItem[];
  instructions: MemoryInstruction[];
  lastManifest: ContextManifest | null;
  playbook: MemoryPlaybook | null;
};
type ExperiencePolicy = "auto" | "pinned" | "muted";

type DesktopRoutes = {
  "/bootstrap": Query<Bootstrap | ProjectLists, { listsOnly?: boolean }>;
  "/sync/wait": Route<SyncWaitRequest, SyncWaitResponse>;
  "/pick_project": Query<{ path: string | null }>;
  "/open_project": Route<{ path: string }, Project>;
  "/project/prepare": Route<ProjectPrepareRequest, ProjectOverview>;
  "/project/status": Route<ProjectStatusRequest, ProjectOverview>;
  "/project/rebind": Route<ProjectRebindRequest, Project>;
  "/project/remove": Route<ProjectRemoveRequest, ProjectRemoveResult>;
  "/project/analyze": Route<ProjectAnalyzeRequest, ProjectAnalysis>;
  "/project/rules/preview": Route<ProjectRuleRequest, ProjectRulePreview>;
  "/project/rules/apply": Route<ProjectRuleApplyRequest, Success>;
  "/open_path": Route<{ path: string }, Success>;
  "/project/tree": Route<{ workspace: string; projectId?: string }, { files: string[]; truncated: boolean }>;
  "/file/content": Route<{ workspace: string; projectId?: string; path: string }, { content: string; binary: boolean; truncated: boolean }>;
  "/file-icons": Query<FileIconPack>;
  "/mentions": Route<{ workspace: string; projectId?: string; query: string }, MentionResults>;
  "/agents": Query<{ agents: AgentInfo[] }>;
  "/observability": Query<ObservabilityResponse, { run_id?: string }>;

  "/run": Route<RunRequest, RunResponse>;
  "/events": Route<RunIdRequest, RunDetail>;
  "/live": Query<LiveSnapshot, LiveQuery>;
  "/cancel": Route<RunIdRequest, Success>;
  "/approve": Route<ApproveRequest, Success & { allow: boolean; remember: boolean }>;
  "/answer": Route<AnswerRequest, Success>;
  "/plan/decide": Route<PlanDecisionRequest, Success & { approved: boolean }>;
  "/tool/retry": Route<{ runId: string; callId: string }, Success & { toolCall: ToolCallItem }>;
  "/tasks/list": Query<{ tasks: TaskSummary[] }, { projectId?: string }>;
  "/task/delete": Route<{ taskId: string }, Success & { taskId: string; deleted: number }>;
  "/task/export": Route<{ taskId: string; format: ExportResult["format"]; save: boolean }, ExportResult>;
  "/thread/approvals": Route<{ threadId: string; clear?: boolean } & Partial<ApprovalRules>, ApprovalRules>;
  "/thread/compact": Route<
    { threadId: string },
    Success & { summary: string; tokensBefore: number; contextUsage: ContextUsage | null; reason: "manual" }
  >;
  "/thread/policy": Route<{ threadId: string; policy: string }, Success & { policy: string }>;
  "/verify": Route<
    { workspace: string; projectId?: string; run_id: string; level: string },
    Success & { level: string; result: VerificationResultPayload }
  >;
  "/run/undo": Route<{ runId: string; paths?: string[] }, Success & { restored: number; removed: number; remaining: number }>;
  "/run/hunks": Route<{ runId: string; path: string }, RunHunksResponse>;
  "/run/revert-hunk": Route<
    { runId: string; path: string; hunkIndex: number },
    Success & { path: string; clearsFile: boolean; remainingHunks: number }
  >;
  "/run/steps": Route<{ runId: string }, RunStepsResponse>;
  "/run/rollback-step": Route<{ runId: string; step: number }, RollbackStepResponse>;

  "/knowledge": Query<KnowledgeResult, { project_id?: string }>;
  "/knowledge_add": Route<KnowledgeInput, { item: KnowledgeItem }>;
  "/knowledge_update": Route<KnowledgeInput & { id: string }, { item: KnowledgeItem }>;
  "/knowledge_delete": Route<{ id: string }, Success>;
  "/knowledge_toggle": Route<{ id: string; enabled: boolean }, Success & { enabled: boolean }>;
  "/knowledge/from_experience": Route<{ experience_id: string; project_id?: string | null }, { proposal: EvolutionProposal }>;
  "/experience_status": Route<
    { id: string; status: "active" | "deprecated" },
    Success & { status: string; policy: ExperiencePolicy }
  >;
  "/experience_policy": Route<{ id: string; policy: ExperiencePolicy }, Success & { policy: ExperiencePolicy }>;
  "/memory/curate": Route<
    { project_id: string; use_model?: boolean },
    { proposal: EvolutionProposal; used_model: boolean; model_error: string | null }
  >;
};

export type Routes = DesktopRoutes & MissionRoutes & EngineeringRoutes & SettingsRoutes & EvolutionRoutes & AgentTeamRoutes & OrgTeamRoutes;
export type Path = keyof Routes;
export type RequestBody<P extends Path> = Routes[P]["args"] extends []
  ? Record<string, never>
  : NonNullable<Routes[P]["args"][0]>;
export type ResponseBody<P extends Path> = Routes[P]["result"];

/** Both NSH and headless tests use this JSON boundary. */
export function createApi(request: (route: Path, rawBody: string) => Promise<string>) {
  function api(route: "/bootstrap", body?: { listsOnly?: false }): Promise<Bootstrap>;
  function api(route: "/bootstrap", body: { listsOnly: true }): Promise<ProjectLists>;
  function api<P extends Path>(route: P, ...args: Routes[P]["args"]): Promise<ResponseBody<P>>;
  async function api<P extends Path>(route: P, ...args: Routes[P]["args"]): Promise<ResponseBody<P>> {
    const [body = {}] = args;
    const raw = await request(route, JSON.stringify(body));
    return JSON.parse(raw);
  }
  return api;
}

export const api = createApi((route, rawBody) => ForgeApi.request(route, rawBody));
