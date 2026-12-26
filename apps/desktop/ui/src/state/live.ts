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
    if (run && (run.status.includes("保存失败") || run.error?.includes("结果保存失败"))) {
      return chat.finishSaveFailure(id, run);
    }
    return chat.finishRun(id);
  };

  let polling = false;
  async function pollLive() {
    if (core.activeRuns().length === 0 || polling) return;
    polling = true;
    const requestedActive = new Set(core.activeRuns());
    try {
      const data = await api("/live");
      const runsMap = (data.runs || {}) as Record<string, LiveRun>;
      const currentActive = new Set(core.activeRuns());
      const targetIds = Array.from(requestedActive).filter((id) => currentActive.has(id));
      core.liveRuns.update((prev) => {
        const next = { ...prev };
        for (const id of targetIds) {
          if (runsMap[id]) next[id] = runsMap[id];
          else delete next[id];
        }
        return next;
      });
      const selected = core.busy() ? core.currentRun() : null;
      if (selected !== null && targetIds.includes(selected)) {
        const run = runsMap[selected];
        if (run) {
          const newlyPending = hasPendingInput(run) && !hasPendingInput(core.live());
          if (newlyPending) core.approvalSideDismissed.set(false);
          core.live.set(run);
          syncChatApprovalSidePanel(run, newlyPending);
        }
        if (!run?.running) await finish(selected, run);
      }
      for (const id of targetIds) {
        if (id === selected) continue;
        const run = runsMap[id];
        if (!run?.running) {
          await finish(id, run);
        } else if (run.pendingApproval || run.pendingQuestion) {
          const thread = core.runs().find((r) => r.id === id)?.threadId || id;
          if (thread !== core.threadId()) {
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
