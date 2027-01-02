import type { ExecutionMode } from "../api/generated";
import type { ReviewItem } from "../lib/approvalReview";
import { parseModelValue } from "../lib/models";
import type { NavPage } from "../lib/navigation";
import type { SettingsSectionId } from "../lib/settings";
import { groupTasks, mergeUnifiedTasks } from "../lib/tasks";
import type { Project, RunRow, VerificationItem } from "../types";
import type { ConversationView } from "./conversation";
import { createApprovalState } from "./owners/approval";
import { createAttachmentState } from "./owners/attachments";
import { createCatalogState } from "./owners/catalog";
import { createChatState } from "./owners/chat";
import { createDeletionState } from "./owners/deletion";
import { createKnowledgeState } from "./owners/knowledge";
import { createMissionState } from "./owners/mission";
import { createVerificationState } from "./owners/verification";
import { createWorkspaceState } from "./owners/workspace";

export type { NavPage };
export { DEFAULT_SETTINGS } from "./owners/catalog";

/**
 * Composes domain-owned state views and the commands needed by state slices.
 * Writable signals never leave their owner modules.
 */
export function createCore(conversation: ConversationView) {
  const { busy, currentRun, selectedRun, threadId, currentPrompt, turns, followUps, live } = conversation;
  const catalog = createCatalogState();
  const chat = createChatState();
  const workspace = createWorkspaceState();
  const mission = createMissionState();
  const approval = createApprovalState();
  const knowledge = createKnowledgeState();
  const verification = createVerificationState();
  const attachments = createAttachmentState();
  const deletion = createDeletionState();

  const view = {
    ...catalog.view,
    ...chat.view,
    ...workspace.view,
    ...mission.view,
    ...approval.view,
    ...knowledge.view,
    ...verification.view,
    ...attachments.view,
    ...deletion.view,
  };
  const {
    project: projectCommand,
    runs: runsCommand,
    ...catalogCommands
  } = catalog.commands;
  const {
    activeRuns: activeRunsCommand,
    agent: agentCommand,
    approvalPolicy: approvalPolicyCommand,
    draft: draftCommand,
    executionMode: executionModeCommand,
    liveRuns: liveRunsCommand,
    model: modelCommand,
    taskAlerts: taskAlertsCommand,
    teamPipeline: teamPipelineCommand,
    thinkingLevel: thinkingLevelCommand,
    verification: verificationCommand,
    ...chatCommands
  } = chat.commands;
  const {
    nav: navCommand,
    notice: noticeCommand,
    onboardingOpen: onboardingOpenCommand,
    rightPanelClosed: rightPanelClosedCommand,
    settingsOpen: settingsOpenCommand,
    settingsSection: settingsSectionCommand,
    treeExpanded: treeExpandedCommand,
    ...workspaceCommands
  } = workspace.commands;
  const {
    missionConfirmMode: missionConfirmModeCommand,
    ...missionCommands
  } = mission.commands;
  const commands = {
    ...catalogCommands,
    ...chatCommands,
    ...workspaceCommands,
    ...missionCommands,
    ...knowledge.commands,
    ...verification.commands,
    ...attachments.commands,
    ...deletion.commands,
  };

  const { project, model, activeRuns, runs, missions, selectedMissionId, missionDetail, notice } = view;
  const deleteBusy = () => deletion.view.taskDeleteBusy() || deletion.view.missionDeleteBusy();
  const deleteError = () => deletion.view.taskDeleteError() || deletion.view.missionDeleteError();
  let noticeTimer: number | undefined;
  const setNotice = (message: string) => {
    if (noticeTimer !== undefined) clearTimeout(noticeTimer);
    noticeCommand.set(message);
    if (message !== "") {
      noticeTimer = setTimeout(() => {
        if (notice() === message) noticeCommand.set("");
      }, 6000);
    }
  };

  const activeDelegation = () => {
    const detail = missionDetail();
    return detail?.threadId && detail.threadId === threadId() && detail.runId === currentRun()
      && !["completed", "cancelled", "failed"].includes(detail.status) ? detail : null;
  };
  const anyBusy = () => busy() || activeRuns().length > 0 || !!activeDelegation();
  const modelSpec = (): { provider: string; id: string } | null => parseModelValue(model());

  /** Recent tasks across every project (one task per thread), so switching projects keeps history visible. */
  const filteredTasks = () =>
    groupTasks(runs()).map((task) => {
      // A run still marked executing/running in SQLite after hours without a live
      // pump is an orphaned post-crash leftover — show it as interrupted, not live.
      if (["executing", "verifying", "recovering", "created"].includes(task.status)) {
        const latest = task.latestRunId ? activeRuns().some((id) => id === task.latestRunId) : false;
        if (!busy() || !selectedRun() || task.latestRunId !== selectedRun()) {
          if (!latest && Date.now() - task.updatedAt > 15 * 60_000) {
            return { ...task, status: "interrupted" };
          }
        }
      }
      return task;
    });
  const unifiedTasks = () => mergeUnifiedTasks(filteredTasks(), missions());
  const standaloneMission = () => !!selectedMissionId() && !threadId();

  const setRightPanelOpen = (page: string, open: boolean) => {
    rightPanelClosedCommand.update((map) => ({ ...map, [page]: !open }));
  };
  const toggleRightPanel = (page: string) => {
    setRightPanelOpen(page, view.rightPanelClosed()[page] === true);
  };
  const navigate = (page: NavPage) => navCommand.set(page);
  const selectSettingsSection = (section: SettingsSectionId) => settingsSectionCommand.set(section);
  const setSettingsOpen = (open: boolean) => settingsOpenCommand.set(open);
  const setOnboardingOpen = (open: boolean) => onboardingOpenCommand.set(open);
  const setDraft = (value: string) => draftCommand.set(value);
  const updateDraft = (update: (value: string) => string) => draftCommand.update(update);
  const setExecutionMode = (value: ExecutionMode) => executionModeCommand.set(value);
  const setTeamPipeline = (value: string) => teamPipelineCommand.set(value);
  const setAgent = (value: string) => agentCommand.set(value);
  const setModel = (value: string) => modelCommand.set(value);
  const setThinkingLevel = (value: string) => thinkingLevelCommand.set(value);
  const setApprovalPolicy = (value: string) => approvalPolicyCommand.set(value);
  const setMissionConfirmMode = (value: "auto" | "key" | "strict") => missionConfirmModeCommand.set(value);
  const setProject = (value: Project | null) => projectCommand.set(value);
  const replaceRuns = (value: RunRow[]) => runsCommand.set(value);
  const addRun = (run: RunRow) => runsCommand.update((list) => [run, ...list]);
  const removeRuns = (ids: Set<string>) => runsCommand.update((list) => list.filter((run) => !ids.has(run.id)));
  const setActiveRuns = (value: string[]) => activeRunsCommand.set(value);
  const addActiveRuns = (ids: string[]) => {
    activeRunsCommand.update((current) => Array.from(new Set([...current, ...ids])));
  };
  const addActiveRun = (id: string) => addActiveRuns([id]);
  const removeActiveRun = (id: string) => {
    activeRunsCommand.update((list) => list.filter((current) => current !== id));
  };
  const removeActiveRuns = (ids: Set<string>) => {
    activeRunsCommand.update((list) => list.filter((id) => !ids.has(id)));
  };
  const setLiveRuns = (value: Record<string, import("../types").LiveRun>) => liveRunsCommand.set(value);
  const updateLiveRuns = (
    update: (current: Record<string, import("../types").LiveRun>) => Record<string, import("../types").LiveRun>,
  ) => liveRunsCommand.update(update);
  const mergeLiveRuns = (value: Record<string, import("../types").LiveRun>) => {
    liveRunsCommand.update((current) => ({ ...value, ...current }));
  };
  const setLiveRun = (id: string, run: import("../types").LiveRun) => {
    liveRunsCommand.update((current) => ({ ...current, [id]: run }));
  };
  const removeLiveRuns = (ids: Set<string>) => {
    liveRunsCommand.update((current) => {
      const next = { ...current };
      for (const id of ids) delete next[id];
      return next;
    });
  };
  const setTaskAlert = (thread: string, kind: "done" | "failed" | "needs_input") => {
    taskAlertsCommand.update((map) => ({ ...map, [thread]: kind }));
  };
  const removeTaskAlert = (thread: string) => {
    taskAlertsCommand.update((map) => {
      if (!(thread in map)) return map;
      const next = { ...map };
      delete next[thread];
      return next;
    });
  };
  const replaceVerification = (items: VerificationItem[]) => verificationCommand.set(items);
  const appendVerification = (item: VerificationItem) => {
    verificationCommand.update((list) => [...list, item]);
  };
  const setExpandedTool = (key: string, value: boolean) => {
    commands.expandedTools.update((map) => ({ ...map, [key]: value }));
  };
  const setTreeExpanded = (value: Record<string, boolean>) => treeExpandedCommand.set(value);
  const openApprovalDetail = (item: ReviewItem, missionSide = false) => {
    approval.commands.show(item, missionSide);
  };
  const dismissApprovalSide = () => {
    approval.commands.dismiss();
  };

  return {
    ...view,
    commands,
    approval: approval.commands,
    deleteBusy, deleteError,
    busy, currentRun, selectedRun, threadId, currentPrompt, turns, followUps, live,
    toggleRightPanel, setRightPanelOpen, setNotice, anyBusy, modelSpec, filteredTasks, unifiedTasks,
    standaloneMission, activeDelegation,
    navigate, selectSettingsSection, setSettingsOpen, setOnboardingOpen,
    setDraft, updateDraft, setExecutionMode, setTeamPipeline, setAgent,
    setModel, setThinkingLevel, setApprovalPolicy, setMissionConfirmMode, setProject,
    replaceRuns, addRun, removeRuns, setActiveRuns, addActiveRuns, addActiveRun, removeActiveRun,
    removeActiveRuns, setLiveRuns, updateLiveRuns, mergeLiveRuns, setLiveRun, removeLiveRuns,
    setTaskAlert, removeTaskAlert, replaceVerification, appendVerification,
    setExpandedTool, setTreeExpanded,
    openApprovalDetail, dismissApprovalSide,
  };
}

export type StoreCore = ReturnType<typeof createCore>;
export type StoreCommands = StoreCore["commands"];
export type ProjectContext = Pick<StoreCore, "project" | "setNotice">;
