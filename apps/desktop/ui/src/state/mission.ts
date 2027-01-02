import { api as forgeApi } from "../api";
import { t } from "../i18n";
import { batch, signal } from "nsh";
import type { MissionDetail, MissionSummary, UiTool } from "../types";
import type { ConfirmMode } from "../lib/timeline";
import type { StoreCommands, StoreCore } from "./core";
import type { ApprovalCommands } from "./owners/approval";
import type { ProjectSelection } from "./settings";
import { missionApprovalItems } from "../lib/approvalReview";

function terminal(m: MissionDetail) {
  return ["completed", "failed", "cancelled"].includes(m.status);
}

function summaryOf(m: MissionDetail): MissionSummary {
  return {
    id: m.id,
    runId: m.runId,
    threadId: m.threadId,
    projectId: m.projectId,
    parentId: m.parentId,
    title: m.title,
    objective: m.objective,
    pipeline: m.pipeline,
    autonomy: m.autonomy,
    status: m.status,
    attention: m.attention,
    pauseReason: m.pauseReason,
    priority: m.priority,
    createdAt: m.createdAt,
    updatedAt: m.updatedAt,
    finishedAt: m.finishedAt,
  };
}

type MissionContext = Pick<StoreCore,
  "missions" | "missionDetail" | "missionEvents" | "missionTrace" | "selectedMissionId" |
  "project" | "projects" | "nav" | "setNotice" | "model" | "thinkingLevel" | "approvalPolicy" |
  "missionConfirmMode" | "missionAttemptTools" | "pendingDeleteMission" | "missionDeleteBusy" |
  "missionDeleteError" | "approvalDetailOpen" | "approvalDetailItem" | "approvalSideDismissed" |
  "taskAlerts" | "activeDelegation" | "busy" | "currentRun" | "draft" | "threadId" |
  "navigate" | "setDraft" | "setMissionConfirmMode" | "removeTaskAlert"
> & {
  approval: ApprovalCommands;
  commands: Pick<StoreCommands,
    "missionDeleteBusy" | "missionDeleteError" | "missionAttemptTools" | "missionDetail" |
    "missionEvents" | "missionTrace" | "missions" | "pendingDeleteMission" |
    "selectedMissionId"
  >;
};

export function createMission(core: MissionContext, deps: ProjectSelection, api = forgeApi) {
  const commands = core.commands;
  const approval = core.approval;
  const {
    missions,
    missionDetail,
    missionEvents,
    missionTrace,
    selectedMissionId,
    project,
    nav,
    setNotice,
    model,
    thinkingLevel,
    approvalPolicy,
    missionConfirmMode,
    missionAttemptTools,
    pendingDeleteMission,
    missionDeleteBusy,
    missionDeleteError,
    approvalDetailOpen,
    approvalDetailItem,
    approvalSideDismissed,
    taskAlerts,
  } = core;

  let requestSeq = 0;
  let selectedAt = 0;
  let appliedAt = 0;
  let refreshing: number | null = null;
  let listSeq = 0;
  const retryEvents = signal(false);
  const retryTrace = signal(false);
  const finalTracePending = signal(false);
  let readingEvents: number | null = null;
  let tracing: number | null = null;
  let traceAgain = false;
  const loadingAttempts = new Set<string>();
  const saveConfirmMode = (mode: ConfirmMode) => api("/settings", { missionConfirmMode: mode }).catch(() => undefined);

  // Only explicit navigation can change the selection, including A → B → A.
  const selectMission = (id: string | null) => {
    selectedAt = ++requestSeq;
    approval.resetDismissed();
    approval.clear();
    commands.missionDetail.set(null);
    commands.missionEvents.set([]);
    commands.missionTrace.set([]);
    retryEvents.set(false);
    retryTrace.set(false);
    finalTracePending.set(false);
    commands.missionAttemptTools.set({});
    loadingAttempts.clear();
    commands.selectedMissionId.set(id);
    return selectedAt;
  };

  const loadEvents = async (mission: MissionDetail) => {
    const selection = selectedAt;
    const since = missionEvents().at(-1)?.seq || 0;
    if (since >= mission.lastSeq || readingEvents === selection) return;
    readingEvents = selection;
    try {
      const res = await api("/mission/events", { id: mission.id, since });
      if (selectedAt !== selection) return;
      const last = missionEvents().at(-1)?.seq || 0;
      const incoming = (res.events || []).filter((event) => event.seq > last);
      if (incoming.length) commands.missionEvents.update((list) => [...list, ...incoming]);
    } catch {
      // Keep the cursor until a successful read, including on terminal details.
    } finally {
      if (readingEvents === selection) readingEvents = null;
      if (selectedAt === selection) {
        const target = missionDetail()?.lastSeq || mission.lastSeq;
        retryEvents.set((missionEvents().at(-1)?.seq || 0) < target);
      }
    }
  };

  const loadTrace = async (id: string) => {
    const selection = selectedAt;
    if (tracing === selection) {
      // A terminal detail can arrive before the previous trace page returns.
      traceAgain = true;
      return;
    }
    tracing = selection;
    try {
      const limit = 1000;
      do {
        traceAgain = false;
        const since = missionTrace().at(-1)?.id || 0;
        const { trace = [] } = await api("/mission/trace", { id, since, limit });
        if (selectedAt !== selection) return;
        const items = trace.filter((item) => item.id > since);
        if (items.length) commands.missionTrace.update((list) => [...list, ...items].slice(-1200));
        if (items.length && trace.length === limit) traceAgain = true;
      } while (traceAgain);
      retryTrace.set(false);
    } catch {
      if (selectedAt === selection) retryTrace.set(true);
    } finally {
      if (tracing === selection) tracing = null;
    }
  };

  const applyDetail = (m: MissionDetail, request: number) => {
    if (request < selectedAt || selectedMissionId() !== m.id) return false;
    const current = missionDetail();
    if (current && m.lastSeq < current.lastSeq) return false;
    if (current && m.lastSeq === current.lastSeq && request <= appliedAt) return false;
    appliedAt = Math.max(request, appliedAt);
    // A worker may append its final trace just after committing the terminal event.
    // Keep the existing wait through one more trace wake or bounded reconciliation.
    if (!terminal(m)) finalTracePending.set(false);
    else if (current && !terminal(current)) finalTracePending.set(true);
    if (current?.runId && !m.runId) {
      m = { ...m, runId: current.runId, threadId: current.threadId };
    }
    if (m.threadId && (m.threadId !== core.threadId() || m.projectId !== project()?.id)) return false;
    commands.missionDetail.set(m);
    if (nav() === "chat") syncSideApprovalPanel();
    listSeq += 1;
    commands.missions.update((list) => [summaryOf(m), ...list.filter((x) => x.id !== m.id)]);
    return true;
  };

  const loadFeeds = (m: MissionDetail, readTrace = true) =>
    Promise.all([loadEvents(m), readTrace && loadTrace(m.id)]);

  const showMission = (m: MissionDetail) => {
    const request = selectMission(m.id);
    if (applyDetail(m, request)) void loadFeeds(m);
  };

  const syncSideApprovalPanel = (dismissed = false) => {
    if (dismissed) approval.dismiss();
    const m = missionDetail();
    const shouldShow = nav() === "chat" && m !== null && m.status === "running" && hasActionableApproval(m) && !approvalSideDismissed();
    if (!shouldShow) {
      approval.clear();
      return;
    }
    const list = importItems(m);
    const cur = list.find((i) => i.key === approvalDetailItem()?.key) || list[0];
    approval.show(cur);
  };

  const refreshMissions = async () => {
    const seq = ++listSeq;
    try {
      const res = await api("/mission/list", {});
      if (seq === listSeq) commands.missions.set(res.missions || []);
    } catch (err) {
      if (seq === listSeq) setNotice(t("error.loadTeamTasksFailed") + String(err));
    }
  };

  // The run, thread and project must still be visible when the first detail arrives.
  const openDelegation = async (id: string, runId: string) => {
    const thread = core.threadId();
    const owner = project()?.id;
    if (!thread || !owner || (core.busy() && runId !== core.currentRun())) return;
    if (selectedMissionId() === id && missionDetail()?.id === id) return;
    const request = selectMission(id);
    try {
      const res = await api("/mission/detail", { id });
      if (selectedAt !== request || thread !== core.threadId() || owner !== project()?.id) return;
      if (res.changed === false || res.mission.id !== id || res.mission.runId !== runId ||
          res.mission.threadId !== thread || res.mission.projectId !== owner) {
        throw new Error(t("mission.taskMismatch"));
      }
      if (applyDetail(res.mission, request)) await loadFeeds(res.mission);
    } catch (err) {
      if (request !== selectedAt) return;
      selectMission(null);
      setNotice(t("error.loadTeamTasksFailed") + String(err));
    }
  };

  const openMission = async (id: string) => {
    const request = selectMission(id);
    core.navigate("chat");
    try {
      const res = await api("/mission/detail", { id });
      if (request !== selectedAt) return;
      if (res.changed === false || res.mission?.id !== id) throw new Error(t("mission.taskMismatch"));
      const mission = res.mission;
      if (mission.threadId) throw new Error(t("mission.taskMismatch"));
      const findProject = () => core.projects().find((p) => p.id === mission.projectId);
      if (!findProject()) await deps.refreshRunLists();
      if (request !== selectedAt) return;
      const owner = findProject();
      if (!owner) throw new Error(t("mission.projectNotFound"));
      if (nav() !== "chat") {
        selectMission(null);
        return;
      }
      // A project switch clears the old Mission and its cursors. Restore only the validated selection.
      batch(() => {
        deps.selectProject(owner);
        if (selectedMissionId() !== id) selectMission(id);
      });
      if (applyDetail(mission, selectedAt)) await loadFeeds(mission);
    } catch (err) {
      if (request !== selectedAt) return;
      selectMission(null);
      setNotice(t("error.loadTeamTasksFailed") + String(err));
    }
  };

  const syncMissionId = () => {
    const current = missionDetail();
    if (!current || current.id !== selectedMissionId()) return null;
    if (current.status === "running" || (!terminal(current) && nav() === "chat")) return current.id;
    // A terminal state can precede either of its final pages on the bridge.
    return finalTracePending() || retryEvents() || retryTrace() ? current.id : null;
  };

  const refreshActiveMission = async (readDetail = true, readTrace = true) => {
    const current = missionDetail();
    if (!current || current.id !== selectedMissionId()) return;
    const id = current.id;
    const selection = selectedAt;
    if (terminal(current) || (nav() !== "chat" && current.status !== "running")) {
      const drain = readTrace && finalTracePending();
      await loadFeeds(current, drain || retryTrace());
      if (drain && selectedAt === selection && missionDetail()?.lastSeq === current.lastSeq) {
        finalTracePending.set(false);
      }
      return;
    }
    if (!readDetail || refreshing === selectedAt) {
      if (readTrace) await loadTrace(id);
      return;
    }
    refreshing = selection;
    try {
      const res = await api("/mission/detail", { id, sinceSeq: current.lastSeq || undefined });
      if (selectedAt !== selection) return;
      if (res.changed !== false && applyDetail(res.mission, selection)) {
        await loadFeeds(res.mission, readTrace || terminal(res.mission));
        return;
      }
    } catch {
      // The event and trace feeds can still be available independently.
    } finally {
      if (refreshing === selection) refreshing = null;
    }
    if (selectedAt !== selection) return;
    await loadFeeds(current, readTrace);
  };

  const action = async (send: (id: string) => Promise<{ mission: MissionDetail }>, failure = t("error.operationFailedLabel")) => {
    const id = missionDetail()?.id;
    if (!id || id !== selectedMissionId()) return;
    const request = ++requestSeq;
    try {
      const { mission } = await send(id);
      if (applyDetail(mission, request)) {
        void loadFeeds(mission);
        return mission;
      }
    } catch (err) {
      if (request >= selectedAt && request >= appliedAt) setNotice(failure + ": " + String(err));
    }
  };

  const startMission = () => action((id) => api("/mission/start", { id }));
  const pauseMission = () => action((id) => api("/mission/pause", { id, reason: "user" }));
  const resumeMission = () => action((id) => api("/mission/resume", { id }));
  const cancelMission = () => action((id) => api("/mission/cancel", { id, reason: "user" }));

  const sendMessage = async (text: string) => {
    const trimmed = text.trim();
    const current = missionDetail();
    if (!current || !trimmed) return;
    const isDraftPlan = current.status === "draft" || (current.status === "running" && current.stages.some((s) => s.kind === "plan" && s.status === "gating"));
    const after = await action((id) => api("/mission/message", {
      id,
      text: trimmed,
      model: model(),
      thinkingLevel: thinkingLevel(),
      approvalPolicy: approvalPolicy(),
    }), t("error.sendInstructionFailed"));
    if (!after) return;
    setNotice(isDraftPlan
      ? t("mission.planRevisedNote")
      : current.status === "running"
      ? t("mission.followUpSentToMembers")
      : t("mission.incrementalPlannedNote"));
    return after;
  };

  const answerInbox = (inboxId: string, decision: "pass" | "fail" | "retry" | "skip", feedback?: string) =>
    action((id) => api("/mission/inbox/answer", { id, inboxId, decision, ...(feedback ? { feedback } : {}) }));

  const answerPlanChange = async (proposalId: string, approved: boolean, feedback?: string) => {
    const m = missionDetail();
    if (!m || !proposalId) return;
    const inboxItem = m.inbox.find(
      (i) => i.status === "open" && (i.payload as Record<string, unknown>)?.proposalId === proposalId,
    );
    if (inboxItem) return answerInbox(inboxItem.id, approved ? "pass" : "fail", feedback);
  };

  const setConfirmMode = async (mode: ConfirmMode) => {
    core.setMissionConfirmMode(mode);
    void saveConfirmMode(mode);
    if (missionDetail() && !terminal(missionDetail()!)) {
      const m = await action((id) => api("/mission/confirm-mode", { id, mode }));
      if (m) setNotice(t("settings.confirmationFrequencySwitched") + (mode === "auto" ? t("settings.fullAuto") : mode === "strict" ? t("common.stepByStep") : t("mission.keyCheckpoints")));
    }
  };

  const loadAttemptTools = async (attemptId: string) => {
    const missionId = missionDetail()?.id;
    if (!missionId || !attemptId || missionAttemptTools()[attemptId] || loadingAttempts.has(attemptId)) return;
    const selection = selectedAt;
    loadingAttempts.add(attemptId);
    try {
      const res = await api("/mission/attempt/tools", { missionId, attemptId });
      if (selection !== selectedAt) return;
      const calls = res.tools || [];
      const tools: UiTool[] = calls.map((c, i) => ({
        key: String(c.toolCallId || c.id || i),
        name: String(c.name || "tool"),
        arg: String(c.argSummary || ""),
        path: String(c.path || ""),
        state: c.success ? "done" : "failed",
        durationMs: Number(c.durationMs || 0),
        output: String(c.output || ""),
        diff: String(c.diff || ""),
        error: String(c.error || ""),
      }));
      commands.missionAttemptTools.update((map) => ({ ...map, [attemptId]: tools }));
    } catch {
      // best effort
    } finally {
      if (selection === selectedAt) loadingAttempts.delete(attemptId);
    }
  };

  const steerAttempt = (attemptId: string, message: string) => action((id) => api("/mission/attempt/steer", { id, attemptId, message }));
  const takeoverAttempt = (attemptId: string) => action((id) => api("/mission/attempt/takeover", { id, attemptId }));
  const handbackAttempt = (attemptId: string, summary?: string) =>
    action((id) => api("/mission/attempt/handback", { id, attemptId, summary: summary && summary.trim() ? summary.trim() : undefined }));
  const rollbackMission = (targetStageId: string) =>
    action((id) => api("/mission/rollback", { id, targetStageId, reason: "rollback from mission control" }));

  const forkMission = async (variant = "plan_override") => {
    const id = missionDetail()?.id;
    if (!id) return;
    const selection = selectedAt;
    try {
      const res = await api("/mission/fork", { id, variant, reason: "what-if" });
      if (selection !== selectedAt) return;
      showMission(res.mission);
      setNotice(t("mission.forkCreated"));
    } catch (err) {
      if (selection === selectedAt) setNotice(t("error.forkFailed") + String(err));
    }
  };

  const adoptFork = async (childId?: string) => {
    const id = childId || missionDetail()?.id;
    if (!id || id !== missionDetail()?.id) return;
    const selection = selectedAt;
    try {
      const res = await api("/mission/fork/adopt", { id });
      listSeq += 1;
      commands.missions.update((list) => list.filter((item) => item.id !== id));
      if (selection !== selectedAt) return;
      showMission(res.mission);
      setNotice(t("mission.forkAdopted"));
    } catch (err) {
      if (selection === selectedAt) setNotice(t("error.adoptForkFailed") + String(err));
    }
  };

  const archiveMission = async () => {
    const id = missionDetail()?.id;
    if (!id) return;
    const selection = selectedAt;
    try {
      await api("/mission/archive", { id });
      listSeq += 1;
      commands.missions.update((list) => list.filter((x) => x.id !== id));
      if (selection !== selectedAt) return;
      selectMission(null);
      setNotice(t("status.teamTaskArchived"));
    } catch (err) {
      if (selection === selectedAt) setNotice(t("error.archiveFailed") + String(err));
    }
  };

  const steerDelegation = async () => {
    const text = core.draft();
    if (!core.activeDelegation() || !text.trim()) return;
    const selection = selectedAt;
    const sent = await sendMessage(text);
    if (sent && selection === selectedAt && core.draft() === text) core.setDraft("");
  };

  const forgetDelegations = (thread: string) => {
    listSeq += 1;
    commands.missions.update((list) => list.filter((item) => item.threadId !== thread));
    if (missionDetail()?.threadId === thread) selectMission(null);
  };

  const askDeleteMission = (m: { id: string; title?: string; objective?: string; status?: string }) => {
    commands.missionDeleteError.set("");
    const summary: MissionSummary = {
      id: m.id,
      projectId: project()?.id || "",
      parentId: null,
      title: m.title || m.objective || t("mission.teamTask"),
      objective: m.objective || "",
      pipeline: "quick",
      autonomy: 1,
      status: m.status || "completed",
      pauseReason: null,
      priority: 0,
      createdAt: 0,
      updatedAt: 0,
      finishedAt: null,
    };
    commands.pendingDeleteMission.set(summary);
  };

  const cancelDeleteMission = () => {
    if (missionDeleteBusy()) return;
    commands.pendingDeleteMission.set(null);
    commands.missionDeleteError.set("");
  };

  const confirmDeleteMission = async () => {
    const target = pendingDeleteMission();
    if (!target || missionDeleteBusy()) return;
    commands.missionDeleteBusy.set(true);
    commands.missionDeleteError.set("");
    try {
      await api("/mission/delete", { id: target.id });
      listSeq += 1;
      commands.missions.update((list) => list.filter((x) => x.id !== target.id));
      core.removeTaskAlert(target.id);
      if (selectedMissionId() === target.id || missionDetail()?.id === target.id) {
        selectMission(null);
      }
      commands.pendingDeleteMission.set(null);
      setNotice(t("mission.teamTaskDeleted"));
    } catch (err) {
      commands.missionDeleteError.set(String(err));
    } finally {
      commands.missionDeleteBusy.set(false);
    }
  };

  return {
    resetMission: () => selectMission(null),
    syncMissionId,
    refreshMissions,
    openDelegation,
    forgetDelegations,
    steerDelegation,
    openMission,
    refreshActiveMission,
    startMission,
    pauseMission,
    resumeMission,
    cancelMission,
    sendMissionMessage: sendMessage,
    answerInbox,
    answerPlanChange,
    setMissionConfirmMode: setConfirmMode,
    loadMissionAttemptTools: loadAttemptTools,
    steerAttempt,
    takeoverAttempt,
    handbackAttempt,
    rollbackMission,
    archiveMission,
    forkMission,
    adoptFork,
    syncSideApprovalPanel,
    askDeleteMission,
    cancelDeleteMission,
    confirmDeleteMission,
  };
}

function hasActionableApproval(m: MissionDetail): boolean {
  return missionApprovalItems(m).length > 0;
}
function importItems(m: MissionDetail) {
  return missionApprovalItems(m);
}
