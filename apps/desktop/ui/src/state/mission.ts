import { api } from "../api";
import type { MissionDetail, MissionEventItem, MissionSummary, MissionTraceItem, UiTool } from "../types";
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

export function createMission(core: StoreCore) {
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
    missionAttemptToolsLoading,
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

  let lastDetailSeq = 0;
  let refreshInFlight = false;
  const missionViewSeq = () => lastDetailSeq;

  const loadEvents = async (id: string, incremental = false) => {
    try {
      const existing = incremental ? missionEvents() : [];
      const since = incremental && existing.length > 0 ? existing[existing.length - 1].seq : 0;
      const res = await api("/mission/events", { id, since });
      if (selectedMissionId() !== id) return;
      const incoming = (res.events || []) as MissionEventItem[];
      if (!incremental || since === 0) {
        missionEvents.set(incoming);
      } else if (incoming.length > 0) {
        const seen = new Set(existing.map((e) => e.seq));
        missionEvents.set([...existing, ...incoming.filter((e) => !seen.has(e.seq))]);
      }
    } catch {
      // keep previous events
    }
  };

  const loadTrace = async (id: string, since = 0) => {
    try {
      const res = await api("/mission/trace", { id, since, limit: 1000 });
      if (selectedMissionId() !== id) return;
      const items = (res.trace || []) as MissionTraceItem[];
      if (items.length === 0) {
        if (since === 0) missionTrace.set([]);
        return;
      }
      if (since === 0) missionTrace.set(items);
      else {
        const known = new Set(missionTrace().map((x) => x.id));
        missionTrace.update((list) => [...list, ...items.filter((x) => !known.has(x.id))].slice(-1200));
      }
    } catch {
      // trace is best-effort
    }
  };

  const applyDetail = (m: MissionDetail, force = false) => {
    // Guard against stale out-of-order responses or identical-seq no-op polls.
    if (!force && selectedMissionId() && selectedMissionId() !== m.id) return;
    const prevSeq = missionDetail()?.id === m.id ? missionDetail()!.lastSeq || 0 : -1;
    if (!force && m.lastSeq && prevSeq >= m.lastSeq) return;
    missionDetail.set(m);
    lastDetailSeq = m.lastSeq || prevSeq;
    syncSideApprovalPanel();
    selectedMissionId.set(m.id);
    missions.update((list) => [summaryOf(m), ...list.filter((x) => x.id !== m.id)]);
  };

  const remember = (m: MissionDetail, clearAttemptCache = false) => {
    const sameMission = missionDetail()?.id === m.id;
    if (clearAttemptCache) missionAttemptTools.set({});
    applyDetail(m, true);
    if (!sameMission) {
      missionTrace.set([]);
      void loadEvents(m.id, false);
      void loadTrace(m.id, 0);
    } else {
      const last = missionTrace().length > 0 ? missionTrace()[missionTrace().length - 1].id : 0;
      void loadEvents(m.id, true);
      void loadTrace(m.id, last);
    }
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
    try {
      const res = await api("/mission/list", {});
      missions.set((res.missions || []) as MissionSummary[]);
    } catch (err) {
      setNotice("读取团队任务失败: " + String(err));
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
    try {
      const mode = confirmMode || missionConfirmMode() || "auto";
      const policy = {
        model: model(),
        thinkingLevel: thinkingLevel(),
        approvalPolicy: approvalPolicy(),
        agent: agent(),
        confirmMode: mode,
        maxAgents: settings().defaultMaxAgents || 6,
        attachments: attachments().map((a) => ({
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
      if (attachments().length > 0) attachments.set([]);
      const m = res.mission as MissionDetail;
      remember(m, true);
      nav.set("team");
      setNotice("");
      void settings_save_mode(core, mode);
      return m;
    } catch (err) {
      setNotice("创建团队任务失败: " + String(err));
    }
  };

  const openMission = async (id: string) => {
    approvalSideDismissed.set(false);
    approvalDetailOpen.set(false);
    approvalDetailItem.set(null);
    selectedMissionId.set(id);
    missionAttemptTools.set({});
    nav.set("team");
    try {
      const res = await api("/mission/detail", { id });
      remember(res.mission as MissionDetail);
    } catch (err) {
      setNotice("读取团队任务失败: " + String(err));
    }
  };

  const refreshActiveMission = async () => {
    const id = selectedMissionId();
    if (!id || refreshInFlight) return;
    const current = missionDetail();
    // Stop polling terminal missions once loaded; off-tab polls also skip idle/terminal missions.
    if (current && current.id === id && ["completed", "failed", "cancelled"].includes(current.status)) {
      return;
    }
    if (nav() !== "team" && (!current || current.status !== "running")) {
      return;
    }
    refreshInFlight = true;
    try {
      const sinceSeq = current && current.id === id && current.lastSeq ? current.lastSeq : undefined;
      const res = await api("/mission/detail", sinceSeq ? { id, sinceSeq } : { id });
      if (selectedMissionId() !== id) return;
      if (res.changed === false) {
        // State unchanged — only fetch incremental trace while running.
        if (current && current.status === "running") {
          const last = missionTrace().length > 0 ? missionTrace()[missionTrace().length - 1].id : 0;
          void loadTrace(id, last);
        }
        return;
      }
      if (res.mission) {
        const next = res.mission as MissionDetail;
        const prevDetail = missionDetail();
        applyDetail(next);
        const last = missionTrace().length > 0 ? missionTrace()[missionTrace().length - 1].id : 0;
        void loadTrace(id, last);
        if (!prevDetail || prevDetail.eventCount !== next.eventCount) {
          void loadEvents(id, true);
        }
      }
    } catch {
      // mission may have been archived or the host is restarting
    } finally {
      refreshInFlight = false;
    }
  };

  const action = async (route: string, extra?: Record<string, unknown>) => {
    const id = selectedMissionId();
    if (!id) return;
    try {
      const res = await api(route, { id, ...(extra || {}) });
      remember(res.mission as MissionDetail);
      return res.mission as MissionDetail;
    } catch (err) {
      setNotice("操作失败: " + String(err));
    }
  };

  const startMission = () => action("/mission/start");
  const pauseMission = () => action("/mission/pause", { reason: "user" });
  const resumeMission = () => action("/mission/resume");
  const cancelMission = () => action("/mission/cancel", { reason: "user" });

  const sendMessage = async (text: string) => {
    const id = selectedMissionId();
    const t = text.trim();
    if (!id || !t) return;
    const current = missionDetail();
    const isDraftPlan = current?.status === "draft" || (current?.status === "running" && current.stages.some((s) => s.kind === "plan" && s.status === "gating"));
    try {
      const res = await api("/mission/message", {
        id,
        text: t,
        model: model(),
        thinkingLevel: thinkingLevel(),
        approvalPolicy: approvalPolicy(),
      });
      remember(res.mission as MissionDetail);
      const after = res.mission as MissionDetail;
      const noticeText = isDraftPlan
        ? "已带着你的修改意见重新调整计划"
        : current?.status === "running"
        ? "补充要求已发送给正在执行的成员"
        : "已按你的新要求规划增量任务（已完成的任务保持不变）";
      setNotice(noticeText);
      if (current?.status === "running" && !isDraftPlan) {
        // Emit a local steer note immediately so the user sees feedback even before workers run next tick.
        setNotice("已发送给正在执行的成员，他们会在当前步骤结束后立即调整");
      }
      void after;
      return after;
    } catch (err) {
      setNotice("发送指令失败: " + String(err));
    }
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
    void settings_save_mode(core, mode);
    if (missionDetail()) {
      const m = await action("/mission/confirm-mode", { mode });
      if (m) setNotice("已切换确认频率：" + (mode === "auto" ? "全自动执行" : mode === "strict" ? "逐步确认" : "关键节点确认"));
    }
  };

  const loadAttemptTools = async (attemptId: string) => {
    if (!attemptId || missionAttemptTools()[attemptId] || missionAttemptToolsLoading()[attemptId]) return;
    missionAttemptToolsLoading.update((m) => ({ ...m, [attemptId]: true }));
    try {
      const res = await api("/mission/attempt/tools", {
        missionId: selectedMissionId() || "",
        attemptId,
      });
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
      missionAttemptToolsLoading.update((m) => ({ ...m, [attemptId]: false }));
    }
  };

  const steerAttempt = (attemptId: string, message: string) => action("/mission/attempt/steer", { attemptId, message });
  const takeoverAttempt = (attemptId: string) => action("/mission/attempt/takeover", { attemptId });
  const handbackAttempt = (attemptId: string, summary?: string) =>
    action("/mission/attempt/handback", { attemptId, summary: summary && summary.trim() ? summary.trim() : undefined });
  const rollbackMission = (targetStageId: string) =>
    action("/mission/rollback", { targetStageId, reason: "rollback from mission control" });

  const forkMission = async (variant = "plan_override") => {
    const id = selectedMissionId();
    if (!id) return;
    try {
      const res = await api("/mission/fork", { id, variant, reason: "what-if" });
      remember(res.mission as MissionDetail, true);
      setNotice("已创建分叉任务（what-if）");
    } catch (err) {
      setNotice("分叉失败: " + String(err));
    }
  };

  const adoptFork = async (childId?: string) => {
    const id = childId || selectedMissionId();
    if (!id) return;
    try {
      const res = await api("/mission/fork/adopt", { id });
      remember(res.mission as MissionDetail, true);
      setNotice("已采纳分叉结果，原分叉已归档");
    } catch (err) {
      setNotice("采纳分叉失败: " + String(err));
    }
  };

  const archiveMission = async () => {
    const id = selectedMissionId();
    if (!id) return;
    try {
      await api("/mission/archive", { id });
      missions.update((list) => list.filter((x) => x.id !== id));
      missionDetail.set(null);
      missionEvents.set([]);
      missionTrace.set([]);
      selectedMissionId.set(null);
      setNotice("团队任务已归档");
    } catch (err) {
      setNotice("归档失败: " + String(err));
    }
  };

  const newMission = () => {
    approvalSideDismissed.set(false);
    approvalDetailOpen.set(false);
    approvalDetailItem.set(null);
    selectedMissionId.set(null);
    missionDetail.set(null);
    missionEvents.set([]);
    missionTrace.set([]);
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
    missionTrace,
    refreshMissions,
    createMission,
    createMissionFromPlan,
    openMission,
    refreshActiveMission,
    startMission,
    pauseMission,
    resumeMission,
    cancelMission,
    sendMessage,
    answerInbox,
    answerPlanChange,
    setConfirmMode,
    loadAttemptTools,
    steerAttempt,
    takeoverAttempt,
    handbackAttempt,
    rollbackMission,
    archiveMission,
    forkMission,
    adoptFork,
    newMission,
    missionViewSeq,
    syncSideApprovalPanel,
    askDeleteMission,
    cancelDeleteMission,
    confirmDeleteMission,
  };
}

function settings_save_mode(core: StoreCore, mode: ConfirmMode) {
  return api("/settings", { missionConfirmMode: mode }).catch(() => undefined);
}

function hasActionableApproval(m: MissionDetail): boolean {
  return missionApprovalItems(m).length > 0;
}
function importItems(m: MissionDetail) {
  return missionApprovalItems(m);
}
