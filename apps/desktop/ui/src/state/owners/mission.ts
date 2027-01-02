import { signal } from "nsh";
import type {
  MissionDetail,
  MissionEventItem,
  MissionSummary,
  MissionTraceItem,
  UiTool,
} from "../../types";
import { createStateCommands, toPublicState } from "../publicState";

/** Mission selection, detail, feeds and confirmation policy. */
export function createMissionState() {
  const missions = signal<MissionSummary[]>([]);
  const selectedMissionId = signal<string | null>(null);
  const missionDetail = signal<MissionDetail | null>(null);
  const missionEvents = signal<MissionEventItem[]>([]);
  const missionTrace = signal<MissionTraceItem[]>([]);
  const missionConfirmMode = signal<"auto" | "key" | "strict">("auto");
  const missionAttemptTools = signal<Record<string, UiTool[]>>({});
  const state = {
    missions, selectedMissionId, missionDetail, missionEvents, missionTrace, missionConfirmMode,
    missionAttemptTools,
  };
  return { view: toPublicState(state), commands: createStateCommands(state) };
}

export type MissionState = ReturnType<typeof createMissionState>;
