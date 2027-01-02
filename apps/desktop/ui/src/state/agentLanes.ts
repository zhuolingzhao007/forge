import { signal } from "nsh";
import { api } from "../api";
import { t } from "../i18n";
import type { AgentLane } from "../types/agentTeam";
import type { StoreCore } from "./core";

/** Per-role conversation lanes bound to a fixed agent preset within one project. */
export function createAgentLanes(
  core: Pick<StoreCore, "project" | "threadId" | "setNotice">,
  deps: { openConversation: (lane: AgentLane, isCurrent: () => boolean) => Promise<void> },
) {
  const agentLanes = signal<AgentLane[]>([]);
  const activeLane = () => agentLanes().find((l) => l.threadId === core.threadId()) ?? null;
  let openSeq = 0;

  const loadAgentLanes = async (): Promise<void> => {
    const project = core.project();
    if (!project) {
      agentLanes.set([]);
      return;
    }
    try {
      const res = await api("/agent-lanes/list", { projectId: project.id });
      if (core.project()?.id !== project.id) return;
      const fetched = res.lanes || [];
      const activeThread = core.threadId();
      const activeMissing = agentLanes().find((l) => l.threadId === activeThread && !fetched.some((f) => f.threadId === activeThread));
      agentLanes.set(activeMissing ? [...fetched, activeMissing] : fetched);
    } catch {
      // Lanes are an optional sidebar enhancement; keep existing entries on failure.
    }
  };

  const openAgentLane = async (agentId: string): Promise<void> => {
    const project = core.project();
    if (!project) {
      core.setNotice(t("composer.selectProjectFirst"));
      return;
    }
    const seq = ++openSeq;
    try {
      const res = await api("/agent-lanes/open", { projectId: project.id, agentId });
      if (seq !== openSeq || core.project()?.id !== project.id) return;
      const lane = res.lane;
      agentLanes.update((list) => {
        const idx = list.findIndex((l) => l.id === lane.id || l.agentId === lane.agentId);
        if (idx < 0) return [...list, lane];
        const next = list.slice();
        next[idx] = lane;
        return next;
      });
      await deps.openConversation(lane, () => seq === openSeq && core.project()?.id === project.id);
    } catch (err) {
      if (seq === openSeq) core.setNotice(t("error.runLoadFailed") + String(err));
    }
  };

  return { agentLanes, activeLane, loadAgentLanes, openAgentLane };
}
