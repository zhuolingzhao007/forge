import type { Route, Success } from "./routes";
import type { AgentLane, RoleInfo, RoleSaveInput } from "../types/agentTeam";

export type AgentTeamRoutes = {
  "/agents/detail": Route<{ id: string }, { agent: RoleInfo }>;
  "/agents/save": Route<RoleSaveInput, { agent: RoleInfo }>;
  "/agents/duplicate": Route<{ id: string; name?: string }, { agent: RoleInfo }>;
  "/agents/archive": Route<{ id: string }, Success>;
  "/agent-lanes/list": Route<{ projectId: string }, { lanes: AgentLane[] }>;
  "/agent-lanes/open": Route<
    { projectId: string; agentId: string; title?: string; newLane?: boolean },
    { lane: AgentLane }
  >;
};
