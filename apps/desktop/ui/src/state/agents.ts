import { signal } from "nsh";
import { api } from "../api";
import type { AgentInfo } from "../types";
import type { StoreCore } from "./core";

/** Agent presets available to the per-conversation agent selector. */
export function createAgents(core: StoreCore) {
  const agents = signal<AgentInfo[]>([]);
  const agentsLoaded = signal(false);

  const loadAgents = async (): Promise<void> => {
    try {
      const res = await api("/agents");
      agents.set((res.agents || []) as AgentInfo[]);
      agentsLoaded.set(true);
    } catch (err) {
      core.setNotice("读取 Agent 预设失败: " + String(err));
    }
  };

  return { agents, agentsLoaded, loadAgents };
}

export type AgentsState = ReturnType<typeof createAgents>;
