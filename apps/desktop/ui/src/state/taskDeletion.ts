import { api } from "../api";
import { t } from "../i18n";
import type { TaskRow } from "../types";
import type { StoreCore } from "./core";

/** Only discard live state and linked history after the parent transaction succeeds. */
export function createTaskDeletion(
  core: StoreCore,
  onDeleted: (thread: string, ids: Set<string>) => void,
  resetChat: () => void,
  refresh: () => Promise<void>,
) {
  const { pendingDelete, deleteBusy, deleteError, setNotice } = core;
  const { runs, selectedRun, threadId, liveRuns, activeRuns, taskAlerts } = core;

  const removeThread = (task: TaskRow) => {
    const ids = new Set([
      ...(task.runIds || []),
      ...runs().filter((r) => (r.threadId || r.id) === task.id).map((r) => r.id),
    ]);
    const sel = selectedRun();
    const wasSelected = (sel !== null && ids.has(sel)) || threadId() === task.id;
    runs.update((list) => list.filter((r) => !ids.has(r.id)));
    activeRuns.update((list) => list.filter((id) => !ids.has(id)));
    liveRuns.update((prev) => {
      const next = { ...prev };
      for (const id of ids) delete next[id];
      return next;
    });
    taskAlerts.update((map) => {
      if (!(task.id in map)) return map;
      const next = { ...map };
      delete next[task.id];
      return next;
    });
    onDeleted(task.id, ids);
    if (wasSelected) {
      resetChat();
      core.draft.set("");
      core.nav.set("chat");
    }
  };

  const askDeleteTask = (task: TaskRow) => {
    deleteError.set("");
    pendingDelete.set(task);
  };

  const cancelDeleteTask = () => {
    if (deleteBusy()) return;
    pendingDelete.set(null);
    deleteError.set("");
  };

  const confirmDeleteTask = async () => {
    const task = pendingDelete();
    if (!task || deleteBusy()) return;
    deleteBusy.set(true);
    deleteError.set("");
    try {
      await api("/task/delete", { taskId: task.id });
      removeThread(task);
      await refresh();
      pendingDelete.set(null);
      setNotice(t("mission.taskDeleted"));
    } catch (err) {
      deleteError.set(String(err));
    } finally {
      deleteBusy.set(false);
    }
  };

  return { askDeleteTask, cancelDeleteTask, confirmDeleteTask };
}
