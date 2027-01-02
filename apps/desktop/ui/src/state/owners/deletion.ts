import { signal } from "nsh";
import type { MissionSummary, TaskRow } from "../../types";
import { createStateCommands, toPublicState } from "../publicState";

/** Confirmation and request state for deleting a task or mission. */
export function createDeletionState() {
  const pendingDelete = signal<TaskRow | null>(null);
  const pendingDeleteMission = signal<MissionSummary | null>(null);
  const taskDeleteBusy = signal(false);
  const taskDeleteError = signal("");
  const missionDeleteBusy = signal(false);
  const missionDeleteError = signal("");
  const state = {
    pendingDelete, pendingDeleteMission, taskDeleteBusy, taskDeleteError,
    missionDeleteBusy, missionDeleteError,
  };
  return { view: toPublicState(state), commands: createStateCommands(state) };
}

export type DeletionState = ReturnType<typeof createDeletionState>;
