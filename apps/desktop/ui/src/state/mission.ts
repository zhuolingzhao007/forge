import { api as forgeApi } from "../api";
import type { MissionDetail, MissionSummary, UiTool } from "../types";
import { autonomyForMode, type ConfirmMode } from "../lib/timeline";
import type { StoreCore } from "./core";
import { missionApprovalItems } from "../lib/approvalReview";

function summaryOf(m: MissionDetail): MissionSummary {
  return {
    id: m.id,
    projectId: m.projectId,
    parentId: m.parentId,
    title: m.title,
    objective: m.objective,
    pipeline: m.pipeline,
    autonomy: m.autonomy,
    status: m.status,
    pauseReason: m.pauseReason,
    priority: m.priority,
    createdAt: m.createdAt,
    updatedAt: m.updatedAt,
    finishedAt: m.finishedAt,
  };
}

export function createMission(core: StoreCore, api = forgeApi) {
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
    agent,
    attachments,
    missionConfirmMode,
    missionAttemptTools,
    pendingDeleteMission,
    deleteBusy,
    deleteError,
    approvalDetailOpen,
    approvalDetailItem,
    approvalSideDismissed,
    rightPanelClosed,
    inspectorTab,
    inspectorTabChosen,
    taskAlerts,
    settings,
  } = core;

  let requestSeq = 0;
  let selectedAt = 0;
  let appliedAt = 0;
  let refreshing: number | null = null;
  let listSeq = 0;
  const loadingAttempts = new Set<string>();
  const saveConfirmMode = (mode: ConfirmMode) => api("/settings", { missionConfirmMode: mode }).catch(() => undefined);

  // Only explicit navigation can change the selection, including A → B → A.
  const selectMission = (id: string | null) => {
    selectedAt = ++requestSeq;
    approvalSideDismissed.set(false);
    approvalDetailOpen.set(false);
    approvalDetailItem.set(null);
    missionDetail.set(null);
    missionEvents.set([]);
    missionTrace.set([]);
    missionAttemptTools.set({});
    loadingAttempts.clear();
    selectedMissionId.set(id);
    return selectedAt;
  };

  const loadEvents = async (mission: MissionDetail) => {
    const selection = selectedAt;
    const since = missionEvents().at(-1)?.seq || 0;
    if (since >= mission.lastSeq) return;
    try {
      const res = await api("/mission/events", { id: mission.id, since });
      if (selectedAt !== selection) return;
      const last = missionEvents().at(-1)?.seq || 0;
      const incoming = (res.events || []).filter((event) => event.seq > last);
      if (incoming.length) missionEvents.update((list) => [...list, ...incoming]);
    } catch {
      // keep previous events
    }
  };

  const loadTrace = async (id: string) => {
    const selection = selectedAt;
    try {
      const since = missionTrace().at(-1)?.id || 0;
      const limit = 1000;
      const res = await api("/mission/trace", { id, since, limit });
      if (selectedAt !== selection) return;
      const last = missionTrace().at(-1)?.id || 0;
      const items = (res.trace || []).filter((item) => item.id > last);
      if (!items.length) return;
      missionTrace.update((list) => [...list, ...items].slice(-1200));
      if (res.trace.length === limit) void loadTrace(id);
    } catch {
      // trace is best-effort
    }
  };

  const applyDetail = (m: MissionDetail, request: number) => {
    if (request < selectedAt || selectedMissionId() !== m.id) return false;
    const current = missionDetail();
    if (current && m.lastSeq < current.lastSeq) return false;
    if (current && m.lastSeq === current.lastSeq && request <= appliedAt) return false;
    appliedAt = request;
    missionDetail.set(m);
    if (nav() === "team") syncSideApprovalPanel();
    listSeq += 1;
    missions.update((list) => [summaryOf(m), ...list.filter((x) => x.id !== m.id)]);
    void loadEvents(m);
    void loadTrace(m.id);
    return true;
  };

  const showMission = (m: MissionDetail) => {
    const request = selectMission(m.id);
    applyDetail(m, request);
  };

  const syncSideApprovalPanel = (dismissed = false) => {
    if (dismissed) approvalSideDismissed.set(true);
    const m = missionDetail();
    const shouldShow = nav() === "team" && m !== null && m.status === "running" && hasActionableApproval(m) && !approvalSideDismissed();
    if (!shouldShow) {
      approvalDetailOpen.set(false);
      approvalDetailItem.set(null);
      if (nav() === "team" && m !== null && (m.status !== "running" || !hasActionableApproval(m))) {
        rightPanelClosed.update((map) => (map.team === true ? map : { ...map, team: true }));
      }
      return;
    }
    const list = importItems(m);
    const cur = list.find((i) => i.key === approvalDetailItem()?.key) || list[0];
    approvalDetailItem.set(cur);
    approvalDetailOpen.set(true);
    rightPanelClosed.update((map) => (map.team === false ? map : { ...map, team: false }));
  };

  const refreshMissions = async () => {
    const seq = ++listSeq;
    try {
      const res = await api("/mission/list", {});
      if (seq === listSeq) missions.set(res.missions || []);
    } catch (err) {
      if (seq === listSeq) setNotice("读取团队任务失败: " + String(err));
    }
  };

  const createMission = async (objective: string, pipeline?: string, autonomy?: number, confirmMode?: ConfirmMode) => {
    const p = project();
    if (!p) {
      setNotice("请先在对话框或顶部选择项目");
      return;
    }
    if (!objective.trim()) {
      setNotice("请描述团队任务的目标");
      return;
    }
    const selection = selectedAt;
    const origin = nav();
    const pending = attachments();
    try {
      const mode = confirmMode || missionConfirmMode() || "auto";
      const policy = {
        model: model(),
        thinkingLevel: thinkingLevel(),
        approvalPolicy: approvalPolicy(),
        agent: agent(),
        confirmMode: mode,
        maxAgents: settings().defaultMaxAgents || 6,
        attachments: pending.map((a) => ({
          name: a.name,
          kind: a.kind,
          mimeType: a.mimeType,
          size: a.size,
          text: a.previewText || "",
        })),
      };
      const res = await api("/mission/create", {
        projectId: p.id,
        objective: objective.trim(),
        pipeline: pipeline || undefined,
        autonomy: autonomy !== undefined ? autonomy : autonomyForMode(mode),
        confirmMode: mode,
        policy,
      });
      if (selection !== selectedAt || project()?.id !== p.id || nav() !== origin) {
        void refreshMissions();
        return;
      }
      if (pending.length && attachments() === pending) attachments.set([]);
      const m = res.mission as MissionDetail;
      nav.set("team");
      showMission(m);
      setNotice("");
      void saveConfirmMode(mode);
      return m;
    } catch (err) {
      if (selection === selectedAt && project()?.id === p.id && nav() === origin) setNotice("创建团队任务失败: " + String(err));
    }
  };

  const openMission = async (id: string) => {
    const request = selectMission(id);
    nav.set("team");
    try {
      const res = await api("/mission/detail", { id });
      if (request !== selectedAt) return;
      if (res.changed === false || res.mission?.id !== id) throw new Error("任务详情与选择不一致");
      applyDetail(res.mission, request);
    } catch (err) {
      if (request !== selectedAt) return;
      selectMission(null);
      setNotice("读取团队任务失败: " + String(err));
    }
  };

  const refreshActiveMission = async () => {
    const current = missionDetail();
    if (!current || refreshing === selectedAt) return;
    const id = current.id;
    // The event cursor may lag a terminal detail after a failed request.
    if (nav() === "team") void loadEvents(current);
    if (["completed", "failed", "cancelled"].includes(current.status)) {
      return;
    }
    if (nav() !== "team" && current.status !== "running") {
      return;
    }
    const selection = selectedAt;
    refreshing = selection;
    try {
      const res = await api("/mission/detail", { id, sinceSeq: current.lastSeq || undefined });
      if (selectedAt !== selection) return;
      if (res.changed !== false && applyDetail(res.mission, selection)) return;
      if (missionDetail()?.status === "running") void loadTrace(id);
    } catch {
      // mission may have been archived or the host is restarting
    } finally {
      if (refreshing === selection) refreshing = null;
    }
  };

  const action = async (route: string, extra?: Record<string, unknown>, failure = "操作失败") => {
    const id = missionDetail()?.id;
    if (!id || id !== selectedMissionId()) return;
    const request = ++requestSeq;
    try {
      const { mission } = await api(route, { id, ...extra });
      if (applyDetail(mission, request)) return mission as MissionDetail;
    } catch (err) {
      if (request >= selectedAt && request >= appliedAt) setNotice(failure + ": " + String(err));
    }
  };

  const startMission = () => action("/mission/start");
  const pauseMission = () => action("/mission/pause", { reason: "user" });
  const resumeMission = () => action("/mission/resume");
  const cancelMission = () => action("/mission/cancel", { reason: "user" });

  const sendMessage = async (text: string) => {
    const t = text.trim();
    const current = missionDetail();
    if (!current || !t) return;
    const isDraftPlan = current.status === "draft" || (current.status === "running" && current.stages.some((s) => s.kind === "plan" && s.status === "gating"));
    const after = await action("/mission/message", {
      text: t,
      model: model(),
      thinkingLevel: thinkingLevel(),
      approvalPolicy: approvalPolicy(),
    }, "发送指令失败");
    if (!after) return;
    setNotice(isDraftPlan
      ? "已带着你的修改意见重新调整计划"
      : current.status === "running"
      ? "已发送给正在执行的成员，他们会在当前步骤结束后立即调整"
      : "已按你的新要求规划增量任务（已完成的任务保持不变）");
    return after;
  };

  const answerInbox = (inboxId: string, decision: "pass" | "fail", feedback?: string) =>
    action("/mission/inbox/answer", { inboxId, decision, ...(feedback ? { feedback } : {}) });

  const answerPlanChange = async (proposalId: string, approved: boolean, feedback?: string) => {
    const m = missionDetail();
    if (!m || !proposalId) return;
    const inboxItem = m.inbox.find(
      (i) => i.status === "open" && (i.payload as Record<string, unknown>)?.proposalId === proposalId,
    );
    if (inboxItem) return answerInbox(inboxItem.id, approved ? "pass" : "fail", feedback);
  };

  const setConfirmMode = async (mode: ConfirmMode) => {
    missionConfirmMode.set(mode);
    void saveConfirmMode(mode);
    if (missionDetail()) {
      const m = await action("/mission/confirm-mode", { mode });
      if (m) setNotice("已切换确认频率：" + (mode === "auto" ? "全自动执行" : mode === "strict" ? "逐步确认" : "关键节点确认"));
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
      const calls = (res.tools || []) as Record<string, unknown>[];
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
      missionAttemptTools.update((map) => ({ ...map, [attemptId]: tools }));
    } catch {
      // best effort
    } finally {
      if (selection === selectedAt) loadingAttempts.delete(attemptId);
    }
  };

  const steerAttempt = (attemptId: string, message: string) => action("/mission/attempt/steer", { attemptId, message });
  const takeoverAttempt = (attemptId: string) => action("/mission/attempt/takeover", { attemptId });
  const handbackAttempt = (attemptId: string, summary?: string) =>
    action("/mission/attempt/handback", { attemptId, summary: summary && summary.trim() ? summary.trim() : undefined });
  const rollbackMission = (targetStageId: string) =>
    action("/mission/rollback", { targetStageId, reason: "rollback from mission control" });

  const forkMission = async (variant = "plan_override") => {
    const id = missionDetail()?.id;
    if (!id) return;
    const selection = selectedAt;
    try {
      const res = await api("/mission/fork", { id, variant, reason: "what-if" });
      if (selection !== selectedAt) return;
      showMission(res.mission);
      setNotice("已创建分叉任务（what-if）");
    } catch (err) {
      if (selection === selectedAt) setNotice("分叉失败: " + String(err));
    }
  };

  const adoptFork = async (childId?: string) => {
    const id = childId || missionDetail()?.id;
    if (!id || id !== missionDetail()?.id) return;
    const selection = selectedAt;
    try {
      const res = await api("/mission/fork/adopt", { id });
      if (selection !== selectedAt) return;
      showMission(res.mission);
      setNotice("已采纳分叉结果，原分叉已归档");
    } catch (err) {
      if (selection === selectedAt) setNotice("采纳分叉失败: " + String(err));
    }
  };

  const archiveMission = async () => {
    const id = missionDetail()?.id;
    if (!id) return;
    const selection = selectedAt;
    try {
      await api("/mission/archive", { id });
      listSeq += 1;
      missions.update((list) => list.filter((x) => x.id !== id));
      if (selection !== selectedAt) return;
      selectMission(null);
      setNotice("团队任务已归档");
    } catch (err) {
      if (selection === selectedAt) setNotice("归档失败: " + String(err));
    }
  };

  const newMission = () => {
    selectMission(null);
    nav.set("team");
  };

  const createMissionFromPlan = (objective: string) => {
    void createMission(objective || "来自对话计划的团队任务");
  };

  const askDeleteMission = (m: { id: string; title?: string; objective?: string; status?: string }) => {
    deleteError.set("");
    const summary: MissionSummary = {
      id: m.id,
      projectId: project()?.id || "",
      parentId: null,
      title: m.title || m.objective || "团队任务",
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
    pendingDeleteMission.set(summary);
  };

  const cancelDeleteMission = () => {
    if (deleteBusy()) return;
    pendingDeleteMission.set(null);
    deleteError.set("");
  };

  const confirmDeleteMission = async () => {
    const target = pendingDeleteMission();
    if (!target || deleteBusy()) return;
    deleteBusy.set(true);
    deleteError.set("");
    try {
      await api("/mission/delete", { id: target.id });
      listSeq += 1;
      missions.update((list) => list.filter((x) => x.id !== target.id));
      taskAlerts.update((map) => {
        if (!(target.id in map)) return map;
        const next = { ...map };
        delete next[target.id];
        return next;
      });
      if (selectedMissionId() === target.id || missionDetail()?.id === target.id) {
        newMission();
      }
      pendingDeleteMission.set(null);
      setNotice("团队任务已删除");
    } catch (err) {
      deleteError.set(String(err));
    } finally {
      deleteBusy.set(false);
    }
  };

  return {
    resetMission: () => selectMission(null),
    refreshMissions,
    createMission,
    createMissionFromPlan,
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
    newMission,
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
