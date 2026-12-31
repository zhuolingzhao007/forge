import type {
  FabricSnapshot, GitAiReview, GitBranches, GitCommitDetail, GitDiff, GitLog, GitStatus, GitSyncOp,
  GitSyncResult, GraphContextResponse, GraphImpactResponse, LayerDiffResponse, WorkspaceLayer,
} from "../types";
import type {
  CodeMapRequest, CodeMapResponse, CodeMapSummaryRequest, CodeMapSummaryResponse,
  FileSymbolsRequest, FileSymbolsResponse, GraphSearchRequest, GraphSearchResponse, SymbolInfo,
} from "./generated";
import type { Query, Route, Success } from "./routes";

type Workspace = { workspace: string };
type GraphSelection = Workspace & { project_id?: string; selection?: SymbolInfo; revision?: number };
type WorkspaceFile = Workspace & { path: string };
type Branch = Route<Workspace & { name: string }, Success & { branch: string }>;
type LayerWrite = { path: string; content: string; size: number; revision: number };
type MaterializedWorkspace = {
  snapshot_id: string;
  root: string;
  file_count: number;
  files_written: number;
  files_removed: number;
  files_unchanged: number;
  bytes_written: number;
};

export type EngineeringRoutes = {
  "/git/status": Route<Workspace, GitStatus>;
  "/git/diff": Route<WorkspaceFile, GitDiff>;
  "/git/stage": Route<
    Workspace & { stage: boolean } & ({ path: string } | { paths: string[] }),
    Success & { stage: boolean; count: number }
  >;
  "/git/commit": Route<Workspace & { message: string }, Success & { output: string }>;
  "/git/branches": Route<Workspace, GitBranches>;
  "/git/branch/create": Branch;
  "/git/branch/switch": Branch;
  "/git/log": Route<Workspace & { limit?: number }, GitLog>;
  "/git/show": Route<Workspace & { sha: string }, GitCommitDetail>;
  "/git/discard": Route<WorkspaceFile, Success & { path: string; untracked: boolean }>;
  "/git/sync": Route<Workspace & { op: GitSyncOp }, GitSyncResult>;
  "/git/ai/commit-message": Route<Workspace, { message: string }>;
  "/git/ai/review": Route<Workspace & { scope: "all" | "staged" }, GitAiReview>;
  "/git/ai/explain": Route<Workspace & ({ path: string } | { sha: string }), { explanation: string; truncated: boolean }>;

  "/graph/search": Route<GraphSearchRequest, GraphSearchResponse>;
  "/graph/context": Route<GraphSelection & { symbols: string[]; depth?: number; max_tokens?: number }, GraphContextResponse>;
  "/graph/impact": Route<GraphSelection & { symbol: string; depth?: number }, GraphImpactResponse>;
  "/graph/map": Route<CodeMapRequest, CodeMapResponse>;
  "/graph/file-symbols": Route<FileSymbolsRequest, FileSymbolsResponse>;
  "/graph/map/summarize": Route<CodeMapSummaryRequest, CodeMapSummaryResponse>;

  "/fabric/capture": Route<{ project_id: string }, { snapshot: FabricSnapshot }>;
  "/fabric/snapshots": Query<{ snapshots: FabricSnapshot[] }, { project_id?: string; limit?: number }>;
  "/fabric/layers": Query<{ layers: WorkspaceLayer[] }, { snapshot_id?: string; limit?: number }>;
  "/fabric/layer/fork": Route<{ snapshot_id: string; owner?: string }, { layer: WorkspaceLayer }>;
  "/fabric/layer/diff": Route<{ layer_id: string }, LayerDiffResponse>;
  "/fabric/layer/write": Route<
    { layer_id: string; path: string; content: string },
    { write: LayerWrite; layer: WorkspaceLayer }
  >;
  "/fabric/materialize": Route<
    { layer_id: string } | { candidate_id: string },
    { snapshot?: FabricSnapshot; materialized: MaterializedWorkspace }
  >;
};
