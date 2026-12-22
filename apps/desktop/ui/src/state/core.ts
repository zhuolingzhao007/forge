import { signal } from "nsh";
import { parseModelValue } from "../lib/models";
import { groupTasks } from "../lib/tasks";
import type {
  ChatAttachment,
  ChatTurn,
  ContextUsage,
  EventItem,
  ExperienceItem,
  FileItem,
  KnowledgeItem,
  LiveRun,
  ModelInfo,
  Project,
  ProviderInfo,
  QueuedFollowUp,
  Report,
  RunDetail,
  RunMeta,
  RunPlan,
  RunRow,
  TaskRow,
  TeamPlan,
  TeamRunState,
  ToolCallItem,
  UiSettings,
  Usage,
  VerificationItem,
} from "../types";

export type NavPage = "chat" | "runs" | "team" | "verify" | "knowledge" | "fabric" | "graph" | "evolution" | "lab" | "git" | "skills" | "cost";

export const DEFAULT_SETTINGS: UiSettings = {
  model: "auto",
  projectId: null,
  theme: null,
  teamMaxAgents: 2,
  teamVerifyLevel: "none",
  teamVerifyNodes: "none",
  contextMode: false,
  showShortcutHints: false,
  thinkingLevel: "medium",
  sandboxTier: "workspace",
  onboardingDone: true,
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
  const onboardingOpen = signal(false);
  const dataDir = signal("");
  const appVersion = signal("");
  const piDir = signal("");
  const legacyPiDir = signal("");
  const modelConfigError = signal<string | null>(null);
  const attachments = signal<ChatAttachment[]>([]);
  const nav = signal<NavPage>("chat");
  /** Right panels closed by the person, per page (absent = open). */
  const rightPanelClosed = signal<Record<string, boolean>>({});
  /** Right panel tab on chat/team: task cockpit or project file tree. */
  const inspectorTab = signal<"overview" | "tree">("overview");
  /** Whether the person picked a tab explicitly (otherwise the default follows the state). */
  const inspectorTabChosen = signal(false);
  /** Workspace-relative file list for the project tree tab (null = not loaded yet). */
  const projectTree = signal<string[] | null>(null);
  const projectTreeBusy = signal(false);
  const projectTreeError = signal("");
  const projectTreeTruncated = signal(false);
  /** Expanded folder paths in the project tree. */
  const treeExpanded = signal<Record<string, boolean>>({});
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
  const verifyResult = signal<VerificationItem | null>(null);
  const expandedTools = signal<Record<string, boolean>>({});
  const pendingDelete = signal<TaskRow | null>(null);
  const deleteBusy = signal(false);
  const deleteError = signal("");
  // Multi-agent team state
  const teamGoal = signal("");
  const teamPlanning = signal(false);
  const teamPlan = signal<TeamPlan | null>(null);
  const teamMaxAgents = signal("2");
  const teamVerifyLevel = signal("none");
  const teamVerifyNodes = signal("none");
  const teamRun = signal<TeamRunState | null>(null);
  const teamRunId = signal<string | null>(null);
  /** Latest snapshot of the team run executing in the background (independent of the viewed task). */
  const activeTeamRun = signal<TeamRunState | null>(null);
  const teamActiveRunId = signal<string | null>(null);
  const teamApprovalPolicy = signal("allow");
  const teamModel = signal("auto");
  const teamThinkingLevel = signal("medium");
  const teamAttachments = signal<ChatAttachment[]>([]);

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

  const teamRunning = () => !!(teamRun()?.running || activeTeamRun()?.running);
  const anyBusy = () => busy() || activeRuns().length > 0 || teamRunning();

  const modelSpec = (): { provider: string; id: string } | null => parseModelValue(model());

  /** Recent tasks across every project (one task per thread), so switching projects keeps history visible. */
  const filteredTasks = () => groupTasks(runs());

  /** Clears detail signals for the current run without touching the turn list. */
  const clearRunDetail = (keepVerifyResult = false) => {
    events.set([]);
    toolCalls.set([]);
    files.set([]);
    report.set(null);
    verification.set([]);
    plan.set(null);
    runMeta.set(null);
    usage.set(null);
    contextUsage.set(null);
    if (!keepVerifyResult) verifyResult.set(null);
  };

  /** Clears the active run view shared by the chat and team views. */
  const clearRunState = (keepVerifyResult = false) => {
    currentRun.set(null);
    live.set(null);
    busy.set(false);
    turns.set([]);
    followUps.set([]);
    clearRunDetail(keepVerifyResult);
  };

  const resetThread = () => {
    selectedRun.set(null);
    threadId.set(null);
    currentPrompt.set("");
    approvalPolicy.set("allow");
    model.set(settings().model || "auto");
    thinkingLevel.set(settings().thinkingLevel || "medium");
    agent.set("auto");
    clearRunState();
  };

  const applyDetail = (detail: RunDetail) => {
    events.set(detail.events || []);
    toolCalls.set(detail.toolCalls || []);
    files.set(detail.files || []);
    report.set(detail.report || null);
    verification.set(detail.verification || []);
    plan.set(detail.plan || null);
    runMeta.set(detail.run || null);
    usage.set(detail.usage || null);
    contextUsage.set(detail.contextUsage || null);
  };

  const toggleRightPanel = (page: string) => {
    rightPanelClosed.update((map) => ({ ...map, [page]: map[page] !== true }));
  };

  const resetTeam = () => {
    teamGoal.set("");
    teamPlanning.set(false);
    teamPlan.set(null);
    teamRun.set(null);
    teamRunId.set(null);
    teamApprovalPolicy.set("allow");
    teamModel.set(settings().model || "auto");
    teamThinkingLevel.set(settings().thinkingLevel || "medium");
  };

  return {
    projects, runs, models, providers, settings, project, model, approvalPolicy, thinkingLevel, agent, draft, busy, currentRun, selectedRun,
    threadId, currentPrompt, turns, followUps, live, activeRuns, liveRuns, events, toolCalls, files, report, verification, plan, runMeta, usage, contextUsage,
    settingsOpen, onboardingOpen, dataDir, appVersion, piDir, legacyPiDir, modelConfigError, attachments, nav,
    rightPanelClosed, toggleRightPanel,
    inspectorTab, inspectorTabChosen, projectTree, projectTreeBusy, projectTreeError, projectTreeTruncated, treeExpanded,
    reviewPath, reviewContent, reviewBinary, reviewTruncated, reviewError, reviewLoading, notice, taskAlerts, backendOk,
    knowledgeItems, experiences, knowledgeBusy, verifyBusy, verifyResult, expandedTools,
    pendingDelete, deleteBusy, deleteError,
    teamGoal, teamPlanning, teamPlan, teamMaxAgents, teamVerifyLevel, teamVerifyNodes, teamRun, teamRunId, activeTeamRun, teamActiveRunId, teamApprovalPolicy,
    teamModel, teamThinkingLevel, teamAttachments,
    setNotice, teamRunning, anyBusy, modelSpec, filteredTasks, clearRunDetail, clearRunState, resetThread, applyDetail, resetTeam,
  };
}

export type StoreCore = ReturnType<typeof createCore>;
