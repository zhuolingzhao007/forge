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

export type ProjectTaskGroup = {
  projectId: string;
  name: string;
  isCurrent: boolean;
  hasActive: boolean;
  latestAt: number;
  tasks: UnifiedTask[];
};

const ACTIVE_TASK_STATUSES = ["executing", "running", "verifying", "exploring", "paused", "recovering", "waiting_approval"];

/** Groups unified tasks by project: current project first, then most recent activity; tasks inside stay newest-first. */
export function groupUnifiedTasksByProject(
  tasks: UnifiedTask[],
  projects: { id: string; name: string }[],
  currentProjectId: string | null,
): ProjectTaskGroup[] {
  const names = new Map(projects.map((p) => [p.id, p.name]));
  const groups = new Map<string, ProjectTaskGroup>();
  for (const task of tasks) {
    const existing = groups.get(task.projectId);
    const active = ACTIVE_TASK_STATUSES.includes(task.status);
    if (existing) {
      existing.tasks.push(task);
      existing.latestAt = Math.max(existing.latestAt, task.updatedAt);
      existing.hasActive = existing.hasActive || active;
    } else {
      groups.set(task.projectId, {
        projectId: task.projectId,
        name: names.get(task.projectId) || task.project || task.projectId,
        isCurrent: task.projectId === currentProjectId,
        hasActive: active,
        latestAt: task.updatedAt,
        tasks: [task],
      });
    }
  }
  const out = Array.from(groups.values());
  for (const g of out) g.tasks.sort((a, b) => b.updatedAt - a.updatedAt);
  return out.sort((a, b) => {
    if (a.isCurrent !== b.isCurrent) return a.isCurrent ? -1 : 1;
    return b.latestAt - a.latestAt;
  });
}

/** Current project and groups with active work start expanded; searching expands every group with matches. */
export function defaultGroupExpanded(group: ProjectTaskGroup, hasCurrentProject: boolean, searching: boolean): boolean {
  if (searching) return true;
  if (!hasCurrentProject) return true;
  return group.isCurrent || group.hasActive;
}

/** A linked Mission belongs to its run. Earlier turns never override a newer reply. */
export function mergeUnifiedTasks(chat: TaskRow[], missions: MissionSummary[]): UnifiedTask[] {
  const linked = new Map<string, MissionSummary>();
  const out: UnifiedTask[] = [];
  for (const m of missions) {
    if (m.threadId && m.runId) {
      linked.set(m.runId, m);
    } else {
      out.push({ id: m.id, kind: "mission", title: m.title, projectId: m.projectId, project: "", status: m.status, updatedAt: m.updatedAt, mission: m });
    }
  }
  for (const task of chat) {
    const candidate = linked.get(task.latestRunId);
    const mission = candidate?.threadId === task.id && candidate.projectId === task.projectId ? candidate : undefined;
    const ongoing = mission && !["completed", "cancelled", "failed"].includes(mission.status);
    out.push({
      id: task.id, kind: "chat", title: task.title, projectId: task.projectId, project: task.project,
      status: ongoing ? mission.status : task.status,
      updatedAt: Math.max(task.updatedAt, mission?.updatedAt || 0),
      chat: task, mission,
    });
  }
  return out.sort((a, b) => b.updatedAt - a.updatedAt);
}
