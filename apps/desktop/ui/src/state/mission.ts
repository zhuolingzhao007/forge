import { api } from "../api";
import type { MissionDetail, MissionEventItem, MissionSummary, MissionTraceItem } from "../types";
import type { StoreCore } from "./core";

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

/** Mission Control 2.0 state: list, detail, and lifecycle commands. */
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
  } = core;

  const loadEvents = async (id: string) => {
    try {
      const res = await api("/mission/events", { id, since: 0 });
      if (selectedMissionId() === id) missionEvents.set((res.events || []) as MissionEventItem[]);
    } catch {
      // keep whatever events we already have
    }
  };

  const loadTrace = async (id: string, since = 0) => {
    try {
      const res = await api("/mission/trace", { id, since });
      if (selectedMissionId() !== id) return;
      const items = (res.trace || []) as MissionTraceItem[];
      if (items.length === 0) return;
      if (since === 0) missionTrace.set(items);
      else missionTrace.update((list) => [...list, ...items].slice(-500));
    } catch {
      // trace is best-effort
    }
  };

  const applyDetail = (m: MissionDetail) => {
    missionDetail.set(m);
    selectedMissionId.set(m.id);
    missions.update((list) => [summaryOf(m), ...list.filter((x) => x.id !== m.id)]);
  };

  const remember = (m: MissionDetail) => {
    applyDetail(m);
    missionTrace.set([]);
    void loadEvents(m.id);
    void loadTrace(m.id, 0);
  };

  const refreshMissions = async () => {
    try {
      const res = await api("/mission/list", {});
      missions.set((res.missions || []) as MissionSummary[]);
    } catch (err) {
      setNotice("读取团队任务失败: " + String(err));
    }
  };

  const createMission = async (objective: string, pipeline?: string, autonomy?: number) => {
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
      const policy = {
        model: model(),
        thinkingLevel: thinkingLevel(),
        approvalPolicy: approvalPolicy(),
        agent: agent(),
        attachments: attachments().map((a) => ({ name: a.name, kind: a.kind, mimeType: a.mimeType, size: a.size, text: a.previewText || "" })),
      };
      const res = await api("/mission/create", {
        projectId: p.id,
        objective: objective.trim(),
        pipeline: pipeline || undefined,
        autonomy: autonomy === undefined ? undefined : autonomy,
        policy,
      });
      if (attachments().length > 0) attachments.set([]);
      const m = res.mission as MissionDetail;
      remember(m);
      nav.set("team");
      setNotice(m.status === "draft" ? "团队任务已创建，可启动执行" : "团队任务已创建");
    } catch (err) {
      setNotice("创建团队任务失败: " + String(err));
    }
  };

  const openMission = async (id: string) => {
    selectedMissionId.set(id);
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
    if (!id) return;
    try {
      const res = await api("/mission/detail", { id });
      if (selectedMissionId() === id) {
        applyDetail(res.mission as MissionDetail);
        const last = missionTrace().length > 0 ? missionTrace()[missionTrace().length - 1].id : 0;
        void loadTrace(id, last);
      }
    } catch {
      // mission may have been archived or the host is restarting
    }
  };

  const action = async (route: string, extra?: Record<string, unknown>) => {
    const id = selectedMissionId();
    if (!id) return;
    try {
      const res = await api(route, { id, ...(extra || {}) });
      remember(res.mission as MissionDetail);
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
    try {
      const res = await api("/mission/message", {
        id,
        text: t,
        model: model(),
        thinkingLevel: thinkingLevel(),
        approvalPolicy: approvalPolicy(),
      });
      remember(res.mission as MissionDetail);
    } catch (err) {
      setNotice("发送指令失败: " + String(err));
    }
  };

  const answerInbox = (inboxId: string, decision: "pass" | "fail") =>
    action("/mission/inbox/answer", { inboxId, decision });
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
      remember(res.mission as MissionDetail);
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
      remember(res.mission as MissionDetail);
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
      selectedMissionId.set(null);
      setNotice("团队任务已归档");
    } catch (err) {
      setNotice("归档失败: " + String(err));
    }
  };

  const newMission = () => {
    selectedMissionId.set(null);
    missionDetail.set(null);
    missionEvents.set([]);
    nav.set("team");
  };

  /** Creates a mission from a chat `submit_plan` objective and opens it. */
  const createMissionFromPlan = (objective: string) => {
    void createMission(objective || "来自对话计划的团队任务");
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
    steerAttempt,
    takeoverAttempt,
    handbackAttempt,
    rollbackMission,
    archiveMission,
    forkMission,
    adoptFork,
    newMission,
  };
}
