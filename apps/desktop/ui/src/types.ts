export type Project = { id: string; name: string; root: string };

export type RunRow = {
  id: string;
  project: string;
  status: string;
  strategy: string;
  request: string;
  createdAt: number;
};

export type Model = { provider: string; id: string };
export type Live = { running: boolean; status: string; transcript: string };
export type EventItem = { seq: number; type: string; createdAt: number };
export type FileItem = { path: string; tool: string };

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

export type RunMeta = { status: string; strategy: string };
