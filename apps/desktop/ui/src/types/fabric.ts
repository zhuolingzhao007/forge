export type FabricSnapshot = {
  id: string;
  project_id: string;
  root_tree: string;
  parent?: string | null;
  source: string;
  metadata?: {
    file_count?: number;
    skipped_large?: string[];
    skipped_unreadable?: string[];
    skipped_non_utf8?: number;
  };
  created_at: number;
};

export type WorkspaceLayer = {
  id: string;
  project_id: string;
  base_snapshot: string;
  root_tree?: string | null;
  overlay: Record<string,
    | { kind: "file"; content: string; size: number; mode: number }
    | { kind: "deleted" }
    | { kind: "symlink"; target: string }
  >;
  owner?: string | null;
  status: string;
  revision: number;
  created_at: number;
  updated_at: number;
};

export type SnapshotChangeItem = {
  path: string;
  kind: string;
  before?: string | null;
  after?: string | null;
  before_size?: number | null;
  after_size?: number | null;
};

export type LayerDiffResponse = {
  layer: WorkspaceLayer;
  diff: { from: string; to: string; changes: SnapshotChangeItem[]; fingerprint: string };
};
