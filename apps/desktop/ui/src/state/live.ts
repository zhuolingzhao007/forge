import { api as desktopApi } from "../api";
import { t, msgKey } from "../i18n";
import type { Success } from "../api/routes";
import type { LiveRun } from "../types";
import type { createChat } from "./chat";
import type { StoreCore } from "./core";
import type { ApprovalCommands } from "./owners/approval";
import type { LiveCommands } from "./conversation";
import type { FilesState } from "./files";

function hasPendingInput(run?: LiveRun | null) {
  return !!(run?.pendingApproval || run?.pendingPlan || run?.pendingQuestion);
}

const inputMessages = {
  pendingApproval: { expired: msgKey("status.approvalExpired"), failure: msgKey("error.approvalFailed") },
  pendingPlan: { expired: msgKey("status.planApprovalExpired"), failure: msgKey("error.submitPlanFailed") },
  pendingQuestion: { expired: msgKey("status.questionExpired"), failure: msgKey("error.submitAnswerFailed") },
};

export function createLiveRuns(
  core: Pick<StoreCore,
    "activeRuns" | "liveRuns" | "currentRun" | "live" | "busy" | "selectedMissionId" | "nav" |
    "runs" | "threadId" | "taskAlerts" | "approvalDetailOpen" |
    "approvalSideDismissed" | "inspectorTab" | "setNotice" | "updateLiveRuns" | "setTaskAlert"
  > & {
    approval: ApprovalCommands;
  },
  chat: Pick<ReturnType<typeof createChat>, "finishRun" | "finishSaveFailure" | "viewVersion"> & LiveCommands & {
    openDelegation?: (id: string, runId: string) => Promise<void>;
  },
  files: Pick<FilesState, "selectInspectorTab">,
  api = desktopApi,
) {
  const approval = core.approval;
  const finish = (id: string, run?: LiveRun) => {
    if (run?.saveFailed) {
      return chat.finishSaveFailure(id, run);
    }
    return chat.finishRun(id);
  };

  let pollSeq = 0;
  let lastEpoch: string | undefined;
  let resetPending = false;
  async function pollLive(epoch?: string) {
    const runIds = core.activeRuns();
    if (!runIds.length) return;
    const request = ++pollSeq;
    const view = chat.viewVersion();
    // A new wait loop (e.g. another Mission selected) can overlap a host restart.
    // Keep the epoch with the cached revisions, including through failed reads.
    if (epoch !== undefined) {
      resetPending ||= lastEpoch !== undefined && lastEpoch !== epoch;
      lastEpoch = epoch;
    }
    try {
      const since: Record<string, number> = {};
      const cached = core.liveRuns();
      for (const id of runIds) {
        const run = id === core.currentRun() ? core.live() : cached[id];
        if (!resetPending && run?.running && run.revision !== undefined) since[id] = run.revision;
      }
      const { runs: runsMap = {}, unchanged = {} } = await api("/live", { runIds, since });
      if (request !== pollSeq || view !== chat.viewVersion()) return;
      const freshBaseline = resetPending;
      resetPending = false;
      const currentActive = new Set(core.activeRuns());
      const selected = core.busy() ? core.currentRun() : null;
      if (selected && currentActive.has(selected) && unchanged[selected] !== undefined) {
        chat.refreshElapsed(selected, unchanged[selected], since[selected]);
      }
      // An absent ID with no unchanged marker still needs the durable /events check.
      const targetIds = runIds.filter((id) => {
        if (!currentActive.has(id)) return false;
        const latest = id === selected ? core.live() : core.liveRuns()[id];
        const revision = runsMap[id]?.revision;
        return freshBaseline || revision === undefined || latest?.revision === undefined || revision >= latest.revision;
      });
      const changedIds = targetIds.filter((id) => unchanged[id] === undefined);
      if (changedIds.length) {
        core.updateLiveRuns((prev) => {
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
          chat.publishLive(run);
          if (run.missionId && run.missionId !== core.selectedMissionId()) {
            void chat.openDelegation?.(run.missionId, selected);
          }
          if (core.nav() === "chat" && !run.missionId) syncChatApprovalSidePanel(run, newlyPending);
        }
        if (!run?.running) await finish(selected, run);
      }
      for (const id of targetIds) {
        if (request !== pollSeq || view !== chat.viewVersion()) return;
        if (id === selected || !core.activeRuns().includes(id)) continue;
        const run = unchanged[id] === undefined ? runsMap[id] : cached[id];
        if (!run?.running && unchanged[id] === undefined) {
          await finish(id, run);
        } else if (hasPendingInput(run)) {
          const thread = core.runs().find((r) => r.id === id)?.threadId || id;
          if (thread !== core.threadId() && core.taskAlerts()[thread] !== "needs_input") {
            core.setTaskAlert(thread, "needs_input");
          }
        }
      }
    } catch {
      // backend may be restarting the agent thread
    }
  }

  const syncChatApprovalSidePanel = (live?: LiveRun | null, forceOpen = false) => {
    const lv = live !== undefined ? live : core.live();
    if (core.nav() !== "chat" || !lv) {
      approval.clear();
      if (core.inspectorTab() === "approval") files.selectInspectorTab("overview");
      return;
    }
    if (!hasPendingInput(lv)) {
      approval.clear();
      approval.resetDismissed();
      if (core.inspectorTab() === "approval") {
        files.selectInspectorTab("overview");
      }
      return;
    }
    if (forceOpen) {
      approval.open();
      files.selectInspectorTab("approval");
    } else if (!core.approvalSideDismissed() && core.approvalDetailOpen()) {
      files.selectInspectorTab("approval");
    }
  };

  const submitInput = async (
    field: keyof typeof inputMessages,
    id: string,
    send: () => Promise<Success>,
    successNotice?: string,
  ) => {
    const runId = core.currentRun();
    const view = chat.viewVersion();
    const stillSelected = () => core.nav() === "chat" && core.currentRun() === runId && chat.viewVersion() === view;
    try {
      const { ok } = await send();
      if (!stillSelected()) return;
      if (!ok) {
        core.setNotice(t(inputMessages[field].expired) + t("chat.refreshingConversation"));
        await pollLive();
        return;
      }
      if (successNotice) core.setNotice(successNotice);
      const live = core.live();
      if (live?.[field]?.id !== id) return;
      chat.resolvePending(field, id);
      syncChatApprovalSidePanel();
    } catch (err) {
      if (stillSelected()) core.setNotice(t(inputMessages[field].failure) + ": " + String(err));
    }
  };

  const approve = (id: string, allow: boolean, remember = false) =>
    submitInput("pendingApproval", id, () => api("/approve", { id, allow, remember }),
      allow && remember ? t("chat.approvedRemembered") : undefined);

  const decidePlan = (id: string, approved: boolean, feedback: string) =>
    submitInput("pendingPlan", id, () => api("/plan/decide", { id, approved, feedback }));

  const answerQuestion = (id: string, answer: string) =>
    submitInput("pendingQuestion", id, () => api("/answer", { id, answer }));

  return { pollLive, syncChatApprovalSidePanel, approve, decidePlan, answerQuestion };
}
