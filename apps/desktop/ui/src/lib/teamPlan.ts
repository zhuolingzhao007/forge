import type { TeamPlan, TeamPlanTask } from "../types";

function stringList(primary: unknown, fallback?: unknown): string[] {
  if (Array.isArray(primary)) return primary.map(String);
  if (Array.isArray(fallback)) return fallback.map(String);
  return [];
}

/** Accepts either a Team page plan or a ProposedPlan from submit_plan and normalizes it. */
export function normalizeTeamPlan(raw: unknown): TeamPlan | null {
  if (!raw || typeof raw !== "object") return null;
  const root = raw as Record<string, unknown>;
  const source = (root.plan && typeof root.plan === "object" ? root.plan : root) as Record<string, unknown>;
  const tasksRaw = Array.isArray(source.tasks) ? source.tasks : [];
  const tasks: TeamPlanTask[] = tasksRaw.map((item, i) => {
    const t = (item && typeof item === "object" ? item : {}) as Record<string, unknown>;
    const task: TeamPlanTask = {
      id: String(t.id ?? t.localId ?? `task-${i + 1}`),
      objective: String(t.objective ?? ""),
      dependsOn: stringList(t.dependsOn, t.depends_on),
      skills: stringList(t.skills),
      kind: String(t.kind ?? "implement"),
      writeScope: stringList(t.writeScope, t.write_scope),
      resources: stringList(t.resources),
      isolation: String(t.isolation ?? "shared"),
      acceptanceIds: stringList(t.acceptanceIds, t.acceptance_ids),
    };
    const agent = typeof t.agent === "string" ? t.agent.trim() : "";
    if (agent && agent !== "auto" && agent !== "default") task.agent = agent;
    return task;
  });
  const acRaw = Array.isArray(source.acceptanceCriteria)
    ? source.acceptanceCriteria
    : Array.isArray(source.acceptance_criteria)
      ? source.acceptance_criteria
      : [];
  return {
    objective: String(source.objective ?? ""),
    acceptanceCriteria: acRaw.map((item) => {
      const a = (item && typeof item === "object" ? item : {}) as Record<string, unknown>;
      return { id: String(a.id ?? ""), description: String(a.description ?? "") };
    }),
    tasks,
  };
}
