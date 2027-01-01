import type { Route, Success } from "./routes";
import type { DirectedNoteView, OrgTeamInfo, OrgTeamSaveInput, OrgTeamSummary } from "../types/orgTeam";

export type OrgTeamRoutes = {
  "/teams/list": Route<{ includeArchived?: boolean }, { teams: OrgTeamSummary[] }>;
  "/teams/detail": Route<{ id: string }, { team: OrgTeamInfo }>;
  "/teams/save": Route<OrgTeamSaveInput, { team: OrgTeamInfo }>;
  "/teams/duplicate": Route<{ id: string; name?: string }, { team: OrgTeamInfo }>;
  "/teams/archive": Route<{ id: string }, Success>;
  "/mission/directed-notes": Route<{ id: string }, { notes: DirectedNoteView[]; limitInbox: { id: string; kind: string; status: string; payload: unknown }[] }>;
};
