import { ForgeApi } from "ui-native";
import type { LiveSnapshot, MissionDetail, MissionEventItem, MissionSummary, MissionTraceItem, RunDetail, RunRequest } from "./types";

type Routes = {
  "/run": { args: [RunRequest]; result: { runId: string; threadId: string; sessionId: string } };
  "/events": { args: [{ run_id: string }]; result: RunDetail };
  "/live": { args: [body?: { runIds?: string[]; since?: Record<string, number> }]; result: LiveSnapshot };
  "/mission/list": { args: [body?: { projectId?: string; limit?: number }]; result: { missions: MissionSummary[] } };
  "/mission/detail": {
    args: [{ id: string; sinceSeq?: number }];
    result: { changed: false } | { changed?: true; mission: MissionDetail };
  };
  "/mission/events": { args: [{ id: string; since: number }]; result: { events: MissionEventItem[] } };
  "/mission/trace": { args: [{ id: string; since: number; limit: number }]; result: { trace: MissionTraceItem[] } };
};

type Route<Path extends string> = Path extends keyof Routes ? Routes[Path] : { args: [body?: unknown]; result: any };

/** Single JSON boundary to the Rust Forge backend. */
export async function api<Path extends string>(route: Path, ...args: Route<Path>["args"]): Promise<Route<Path>["result"]> {
  const [body = {}] = args;
  const raw = await ForgeApi.request(route, JSON.stringify(body));
  return JSON.parse(raw);
}
