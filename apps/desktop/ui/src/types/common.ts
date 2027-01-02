export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };

export type Project = { id: string; name: string; root: string; updatedAt?: number };

export type RunRow = {
  id: string;
  projectId: string;
  project: string;
  status: string;
  strategy: string;
  request: string;
  createdAt: number;
  updatedAt?: number;
  threadId?: string;
};

/** One conversation task: a thread grouping all runs created by follow-ups/retries. */
export type TaskRow = {
  id: string;
  title: string;
  projectId: string;
  project: string;
  status: string;
  strategy: string;
  createdAt: number;
  updatedAt: number;
  runIds: string[];
  latestRunId: string;
  runCount: number;
};
