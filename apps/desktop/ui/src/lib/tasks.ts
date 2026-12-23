import type { MissionSummary, RunRow, TaskRow } from "../types";

/** Groups runs into tasks by conversation thread; threadless runs are single-run tasks. */
export function groupTasks(runs: RunRow[]): TaskRow[] {
  const groups = new Map<string, RunRow[]>();
  for (const run of runs) {
    const key = run.threadId || run.id;
    const list = groups.get(key);
    if (list) list.push(run);
    else groups.set(key, [run]);
  }
  const tasks: TaskRow[] = [];
  for (const [id, list] of groups) {
    const ordered = list.slice().sort((a, b) => a.createdAt - b.createdAt);
    const first = ordered[0];
    const latest = ordered[ordered.length - 1];
    tasks.push({
      id,
      title: first.request,
      projectId: latest.projectId,
      project: latest.project,
      status: latest.status,
      strategy: latest.strategy,
      createdAt: first.createdAt,
      updatedAt: latest.updatedAt || latest.createdAt,
      runIds: ordered.map((r) => r.id),
      latestRunId: latest.id,
      runCount: ordered.length,
    });
  }
  return tasks.sort((a, b) => b.updatedAt - a.updatedAt);
}


export type UnifiedTask = {
  id: string;
  kind: "chat" | "mission";
  title: string;
  projectId: string;
  project: string;
  status: string;
  updatedAt: number;
  chat?: TaskRow;
  mission?: MissionSummary;
};

/** Merges ordinary chat tasks and Mission team tasks into one ordered list. */
export function mergeUnifiedTasks(chat: TaskRow[], missions: MissionSummary[]): UnifiedTask[] {
  const out: UnifiedTask[] = [];
  for (const t of chat) {
    out.push({ id: t.id, kind: "chat", title: t.title, projectId: t.projectId, project: t.project, status: t.status, updatedAt: t.updatedAt, chat: t });
  }
  for (const m of missions) {
    out.push({ id: m.id, kind: "mission", title: m.title, projectId: m.projectId, project: "", status: m.status, updatedAt: m.updatedAt, mission: m });
  }
  return out.sort((a, b) => b.updatedAt - a.updatedAt);
}
