import { api } from "../api";
import type { LiveRun } from "../types";
import type { createChat } from "./chat";
import type { StoreCore } from "./core";
import type { FilesState } from "./files";

function hasPendingInput(run?: LiveRun | null) {
  return !!(run?.pendingApproval || run?.pendingPlan || run?.pendingQuestion);
}

export function createLiveRuns(
  core: StoreCore,
  chat: Pick<ReturnType<typeof createChat>, "finishRun" | "finishSaveFailure">,
  files: Pick<FilesState, "selectInspectorTab">,
) {
  const finish = (id: string, run?: LiveRun) => {
    if (run?.saveFailed) {
      return chat.finishSaveFailure(id, run);
    }
    return chat.finishRun(id);
  };

  let polling = false;
  async function pollLive() {
    if (core.activeRuns().length === 0 || polling) return;
    polling = true;
    const runIds = core.activeRuns();
    try {
      const since: Record<string, number> = {};
      const cached = core.liveRuns();
      for (const id of runIds) {
        const run = id === core.currentRun() ? core.live() : cached[id];
        if (run?.running && run.revision !== undefined) since[id] = run.revision;
      }
      const { runs: runsMap = {}, unchanged = {} } = await api("/live", { runIds, since });
      const currentActive = new Set(core.activeRuns());
      const selected = core.busy() ? core.currentRun() : null;
      if (selected && currentActive.has(selected) && unchanged[selected] !== undefined) {
        core.live.update((run) => run && run.revision === since[selected]
          ? { ...run, elapsedMs: unchanged[selected] }
          : run);
      }
      // An absent ID with no unchanged marker still needs the durable /events check.
      const targetIds = runIds.filter((id) => currentActive.has(id));
      const changedIds = targetIds.filter((id) => unchanged[id] === undefined);
      if (changedIds.length) {
        core.liveRuns.update((prev) => {
          const next = { ...prev };
          for (const id of changedIds) {
            if (runsMap[id]?.running) next[id] = runsMap[id];
            else delete next[id];
          }
          return next;
        });
      }
      if (selected !== null && changedIds.includes(selected)) {
        const run = runsMap[selected];
        if (run) {
          const newlyPending = hasPendingInput(run) && !hasPendingInput(core.live());
          core.live.set(run);
          if (core.nav() === "chat") syncChatApprovalSidePanel(run, newlyPending);
        }
        if (!run?.running) await finish(selected, run);
      }
      for (const id of targetIds) {
        if (id === selected) continue;
        const run = unchanged[id] === undefined ? runsMap[id] : cached[id];
        if (!run?.running && unchanged[id] === undefined) {
          await finish(id, run);
        } else if (hasPendingInput(run)) {
          const thread = core.runs().find((r) => r.id === id)?.threadId || id;
          if (thread !== core.threadId() && core.taskAlerts()[thread] !== "needs_input") {
            core.taskAlerts.update((map) => ({ ...map, [thread]: "needs_input" }));
          }
        }
      }
    } catch {
      // backend may be restarting the agent thread
    } finally {
      polling = false;
    }
  }

  const syncChatApprovalSidePanel = (live?: LiveRun | null, forceOpen = false) => {
    const lv = live !== undefined ? live : core.live();
    if (core.nav() !== "chat" || !lv) {
      core.approvalDetailOpen.set(false);
      core.approvalDetailItem.set(null);
      if (core.inspectorTab() === "approval") files.selectInspectorTab("overview");
      return;
    }
    if (!hasPendingInput(lv)) {
      core.approvalDetailOpen.set(false);
      core.approvalDetailItem.set(null);
      core.approvalSideDismissed.set(false);
      if (core.inspectorTab() === "approval") {
        files.selectInspectorTab("overview");
      }
      return;
    }
    if (forceOpen) {
      core.approvalSideDismissed.set(false);
      core.approvalDetailOpen.set(true);
      files.selectInspectorTab("approval");
    } else if (!core.approvalSideDismissed() && core.approvalDetailOpen()) {
      files.selectInspectorTab("approval");
    }
  };

  const approve = async (id: string, allow: boolean, remember = false) => {
    try {
      await api("/approve", { id, allow, remember });
      if (allow && remember) core.setNotice("已批准并记住，本次对话后续同类操作将自动允许");
      core.live.update((lv) => (lv && lv.pendingApproval && lv.pendingApproval.id === id ? { ...lv, pendingApproval: null } : lv));
      syncChatApprovalSidePanel();
    } catch (err) {
      core.setNotice("审批失败: " + String(err));
    }
  };

  const decidePlan = async (id: string, approved: boolean, feedback: string) => {
    try {
      await api("/plan/decide", { id, approved, feedback });
      core.live.update((lv) => (lv && lv.pendingPlan && lv.pendingPlan.id === id ? { ...lv, pendingPlan: null } : lv));
      syncChatApprovalSidePanel();
    } catch (err) {
      core.setNotice("提交计划审批失败: " + String(err));
    }
  };

  const answerQuestion = async (id: string, answer: string) => {
    try {
      await api("/answer", { id, answer });
      core.live.update((lv) => (lv && lv.pendingQuestion && lv.pendingQuestion.id === id ? { ...lv, pendingQuestion: null } : lv));
      syncChatApprovalSidePanel();
    } catch (err) {
      core.setNotice("回答失败: " + String(err));
    }
  };

  return { pollLive, syncChatApprovalSidePanel, approve, decidePlan, answerQuestion };
}
