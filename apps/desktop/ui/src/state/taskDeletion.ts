import { api } from "../api";
import { t } from "../i18n";
import type { TaskRow } from "../types";
import type { StoreCommands, StoreCore } from "./core";

type TaskDeletionContext = Pick<StoreCore,
  "pendingDelete" | "taskDeleteBusy" | "taskDeleteError" | "runs" | "selectedRun" | "threadId" |
  "setNotice" |
  "removeRuns" | "removeActiveRuns" | "removeLiveRuns" | "removeTaskAlert" |
  "setDraft" | "navigate"
> & {
  commands: Pick<StoreCommands,
    "pendingDelete" | "taskDeleteBusy" | "taskDeleteError"
  >;
};

/** Only discard live state and linked history after the parent transaction succeeds. */
export function createTaskDeletion(
  core: TaskDeletionContext,
  onDeleted: (thread: string, ids: Set<string>) => void,
  resetChat: () => void,
  refresh: () => Promise<void>,
) {
  const { pendingDelete, taskDeleteBusy, taskDeleteError } = core;
  const { runs, selectedRun, threadId } = core;
  const { setNotice } = core;
  const {
    pendingDelete: pendingDeleteCommand,
    taskDeleteBusy: taskDeleteBusyCommand,
    taskDeleteError: taskDeleteErrorCommand,
  } = core.commands;

  const removeThread = (task: TaskRow) => {
    const ids = new Set([
      ...(task.runIds || []),
      ...runs().filter((r) => (r.threadId || r.id) === task.id).map((r) => r.id),
    ]);
    const sel = selectedRun();
    const wasSelected = (sel !== null && ids.has(sel)) || threadId() === task.id;
    core.removeRuns(ids);
    core.removeActiveRuns(ids);
    core.removeLiveRuns(ids);
    core.removeTaskAlert(task.id);
    onDeleted(task.id, ids);
    if (wasSelected) {
      resetChat();
      core.setDraft("");
      core.navigate("chat");
    }
  };

  const askDeleteTask = (task: TaskRow) => {
    taskDeleteErrorCommand.set("");
    pendingDeleteCommand.set(task);
  };

  const cancelDeleteTask = () => {
    if (taskDeleteBusy()) return;
    pendingDeleteCommand.set(null);
    taskDeleteErrorCommand.set("");
  };

  const confirmDeleteTask = async () => {
    const task = pendingDelete();
    if (!task || taskDeleteBusy()) return;
    taskDeleteBusyCommand.set(true);
    taskDeleteErrorCommand.set("");
    try {
      await api("/task/delete", { taskId: task.id });
      removeThread(task);
      await refresh();
      pendingDeleteCommand.set(null);
      setNotice(t("mission.taskDeleted"));
    } catch (err) {
      taskDeleteErrorCommand.set(String(err));
    } finally {
      taskDeleteBusyCommand.set(false);
    }
  };

  return { askDeleteTask, cancelDeleteTask, confirmDeleteTask };
}
