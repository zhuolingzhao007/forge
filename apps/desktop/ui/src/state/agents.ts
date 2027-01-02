import { signal } from "nsh";
import { t } from "../i18n";
import { api } from "../api";
import type { AgentInfo } from "../types";
import type { StoreCore } from "./core";

/** Agent presets available to the per-conversation agent selector. */
export function createAgents(core: Pick<StoreCore, "setNotice">) {
  const agents = signal<AgentInfo[]>([]);
  const agentsLoaded = signal(false);

  const loadAgents = async (): Promise<void> => {
    try {
      const res = await api("/agents");
      agents.set(res.agents || []);
      agentsLoaded.set(true);
    } catch (err) {
      core.setNotice(t("error.loadAgentPresetsFailed") + String(err));
    }
  };

  return { agents, agentsLoaded, loadAgents };
}

export type AgentsState = ReturnType<typeof createAgents>;
