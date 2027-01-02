import { signal } from "nsh";
import type { ExecutionMode } from "../api/generated";
import { parseModelValue } from "../lib/models";
import type { NavPage } from "../lib/navigation";
import { groupTasks, mergeUnifiedTasks } from "../lib/tasks";
import type { SettingsSectionId } from "../lib/settings";
import type {
  ChatAttachment,
  ChatTurn,
  ContextUsage,
  EventItem,
  ExperienceItem,
  FileItem,
  KnowledgeItem,
  LiveRun,
  MissionDetail,
  MissionEventItem,
  MissionSummary,
  MissionTraceItem,
  ModelInfo,
  Project,
  ProviderInfo,
  QueuedFollowUp,
  Report,
  RunMeta,
  RunPlan,
  RunRow,
  TaskRow,
  ToolCallItem,
  UiSettings,
  Usage,
  VerificationItem,
} from "../types";

export type { NavPage };

export const DEFAULT_SETTINGS: UiSettings = {
  model: "auto",
  projectId: null,
  scope: "minimal",
  theme: null,
  codeTheme: "default",
  language: "zh",
  contextMode: false,
  showShortcutHints: false,
  thinkingLevel: "medium",
  sandboxTier: "workspace",
  defaultApprovalPolicy: "allow",
  defaultMaxAgents: 3,
  missionConfirmMode: "auto",
  onboardingDone: true,
  autoEvolve: true,
};

/** Shared reactive state and derived selectors used by every store slice. */
export function createCore() {
  const projects = signal<Project[]>([]);
  const runs = signal<RunRow[]>([]);
  const models = signal<ModelInfo[]>([]);
  const providers = signal<ProviderInfo[]>([]);
  const settings = signal<UiSettings>(DEFAULT_SETTINGS);
  const project = signal<Project | null>(null);
  const model = signal("auto");
  /** Approval policy of the current conversation thread (not global). */
  const approvalPolicy = signal("allow");
  /** Reasoning effort of the current conversation (not global). */
  const thinkingLevel = signal("medium");
  /** Active agent preset id for the current conversation (not global). */
  const agent = signal("auto");
  const executionMode = signal<ExecutionMode>("auto");
  const teamPipeline = signal("quick");
  const draft = signal("");
  const busy = signal(false);
  const currentRun = signal<string | null>(null);
  const selectedRun = signal<string | null>(null);
  const threadId = signal<string | null>(null);
  const currentPrompt = signal("");
  const turns = signal<ChatTurn[]>([]);
  /** Follow-ups queued while the active run is executing; auto-sent in order when it finishes. */
  const followUps = signal<QueuedFollowUp[]>([]);
  const live = signal<LiveRun | null>(null);
  /** Run ids currently executing across all tasks (background-aware, drives live polling). */
  const activeRuns = signal<string[]>([]);
  /** Latest /live map of all runs, used to hydrate a running task when switching to it. */
  const liveRuns = signal<Record<string, LiveRun>>({});
  const events = signal<EventItem[]>([]);
  const toolCalls = signal<ToolCallItem[]>([]);
  const files = signal<FileItem[]>([]);
  const report = signal<Report | null>(null);
  const verification = signal<VerificationItem[]>([]);
  const plan = signal<RunPlan | null>(null);
  const runMeta = signal<RunMeta | null>(null);
  const usage = signal<Usage | null>(null);
  const contextUsage = signal<ContextUsage | null>(null);
  const settingsOpen = signal(false);
  const settingsSection = signal<SettingsSectionId>("general");
  const onboardingOpen = signal(false);
  const dataDir = signal("");
  const appVersion = signal("");
  const piDir = signal("");
  const legacyPiDir = signal("");
  const modelConfigError = signal<string | null>(null);
  const attachments = signal<ChatAttachment[]>([]);
  // Reselecting the current page refreshes its data without remounting it.
  const nav = signal<NavPage>("chat", { equals: false });
  /** Right panels closed per page; chat starts closed until opened from the toggle. */
  const rightPanelClosed = signal<Record<string, boolean>>({ chat: true });
  /** Right panel tab on chat/team: task cockpit or project file tree. */
  const inspectorTab = signal<"overview" | "tree" | "approval">("overview");
  /** Whether the person picked a tab explicitly (otherwise the default follows the state). */
  const inspectorTabChosen = signal(false);
  const approvalDetailOpen = signal(false);
  const approvalSideDismissed = signal(false);
  const approvalDetailItem = signal<import("../lib/approvalReview").ReviewItem | null>(null);
  /** Workspace-relative file list for the project tree tab (null = not loaded yet). */
  const projectTree = signal<string[] | null>(null);
  const projectTreeBusy = signal(false);
  const projectTreeError = signal("");
  const projectTreeTruncated = signal(false);
  /** Expanded folder paths in the project tree. */
  const treeExpanded = signal<Record<string, boolean>>({});
  /** Optional target line range to reveal when opening a file in the review overlay. */
  const reviewTarget = signal<{ line: number; endLine?: number } | null>(null);
  /** File open in the in-app review overlay (path + optional change info). */
  const reviewPath = signal<string | null>(null);
  /** Full text of the file being reviewed; null while loading or unavailable. */
  const reviewContent = signal<string | null>(null);
  const reviewBinary = signal(false);
  const reviewTruncated = signal(false);
  const reviewError = signal("");
  const reviewLoading = signal(false);
  const notice = signal("");
  /** Attention markers for background tasks: finished, failed, or waiting for input. */
  const taskAlerts = signal<Record<string, "done" | "failed" | "needs_input">>({});
  const backendOk = signal(true);
  const knowledgeItems = signal<KnowledgeItem[]>([]);
  const experiences = signal<ExperienceItem[]>([]);
  const knowledgeBusy = signal(false);
  const verifyBusy = signal(false);
  const verifyTurnId = signal<string | null>(null);
  const expandedTools = signal<Record<string, boolean>>({});
  const pendingDelete = signal<TaskRow | null>(null);
  const pendingDeleteMission = signal<MissionSummary | null>(null);
  const deleteBusy = signal(false);
  const deleteError = signal("");
  // Mission Control state (Mission 2.0)
  const missions = signal<MissionSummary[]>([]);
  const selectedMissionId = signal<string | null>(null);
  const standaloneMission = () => !!selectedMissionId() && !threadId();
  const missionDetail = signal<MissionDetail | null>(null);
  const missionEvents = signal<MissionEventItem[]>([]);
  const missionTrace = signal<MissionTraceItem[]>([]);
  const missionConfirmMode = signal<"auto" | "key" | "strict">("auto");
  const missionAttemptTools = signal<Record<string, import("../types").UiTool[]>>({});

  let noticeTimer: number | undefined = undefined;
  const setNotice = (msg: string) => {
    if (noticeTimer !== undefined) clearTimeout(noticeTimer);
    notice.set(msg);
    if (msg !== "") {
      noticeTimer = setTimeout(() => {
        if (notice() === msg) notice.set("");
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
    groupTasks(runs()).map((t) => {
      // A run still marked executing/running in SQLite after hours without a live
      // pump is an orphaned post-crash leftover — show it as interrupted, not live.
      const st = t.status;
      if (["executing", "verifying", "recovering", "created"].includes(st)) {
        const latest = t.latestRunId ? activeRuns().some((id) => id === t.latestRunId) : false;
        if (!busy() || !selectedRun() || t.latestRunId !== selectedRun()) {
          if (!latest && Date.now() - t.updatedAt > 15 * 60_000) {
            return { ...t, status: "interrupted" };
          }
        }
      }
      return t;
    });
  const unifiedTasks = () => mergeUnifiedTasks(filteredTasks(), missions());

  const toggleRightPanel = (page: string) => {
    rightPanelClosed.update((map) => ({ ...map, [page]: map[page] !== true }));
  };

  return {
    projects, runs, models, providers, settings, project, model, approvalPolicy, thinkingLevel, agent, draft, busy, currentRun, selectedRun,
    threadId, currentPrompt, turns, followUps, live, activeRuns, liveRuns, events, toolCalls, files, report, verification, plan, runMeta, usage, contextUsage,
    settingsOpen, settingsSection, onboardingOpen, dataDir, appVersion, piDir, legacyPiDir, modelConfigError, attachments, nav,
    rightPanelClosed, toggleRightPanel,
    inspectorTab, inspectorTabChosen, approvalDetailOpen, approvalSideDismissed, approvalDetailItem, projectTree, projectTreeBusy, projectTreeError, projectTreeTruncated, treeExpanded,
    reviewPath, reviewTarget, reviewContent, reviewBinary, reviewTruncated, reviewError, reviewLoading, notice, taskAlerts, backendOk,
    knowledgeItems, experiences, knowledgeBusy, verifyBusy, verifyTurnId, expandedTools,
    pendingDelete, pendingDeleteMission, deleteBusy, deleteError,
    missions, selectedMissionId, missionDetail, missionEvents, missionTrace, missionConfirmMode, missionAttemptTools,
    setNotice, anyBusy, modelSpec, filteredTasks, unifiedTasks,
    executionMode, teamPipeline, standaloneMission, activeDelegation,
  };
}

export type StoreCore = ReturnType<typeof createCore>;
export type ProjectContext = Pick<StoreCore, "project" | "setNotice">;
