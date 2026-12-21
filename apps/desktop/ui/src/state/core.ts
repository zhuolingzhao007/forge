import { signal } from "nsh";
import { parseModelValue } from "../lib/models";
import { groupTasks } from "../lib/tasks";
import type {
  ChatAttachment,
  ChatTurn,
  EventItem,
  ExperienceItem,
  FileItem,
  KnowledgeItem,
  LiveRun,
  ModelInfo,
  Project,
  ProviderInfo,
  Report,
  RunDetail,
  RunMeta,
  RunPlan,
  RunRow,
  TaskRow,
  TeamPlan,
  TeamRunState,
  UiSettings,
  Usage,
  VerificationItem,
} from "../types";

export type NavPage = "chat" | "runs" | "team" | "verify" | "knowledge" | "fabric" | "graph" | "evolution" | "lab";

export const DEFAULT_SETTINGS: UiSettings = {
  model: "auto",
  projectId: null,
  theme: null,
  teamMaxAgents: 2,
  teamVerifyLevel: "none",
  contextMode: false,
  showShortcutHints: false,
  thinkingLevel: "medium",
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
  const draft = signal("");
  const busy = signal(false);
  const currentRun = signal<string | null>(null);
  const selectedRun = signal<string | null>(null);
  const threadId = signal<string | null>(null);
  const currentPrompt = signal("");
  const turns = signal<ChatTurn[]>([]);
  const live = signal<LiveRun | null>(null);
  const events = signal<EventItem[]>([]);
  const files = signal<FileItem[]>([]);
  /** Selected changed file by task/thread id; task switching keeps each choice. */
  const selectedFiles = signal<Record<string, string>>({});
  const report = signal<Report | null>(null);
  const verification = signal<VerificationItem[]>([]);
  const plan = signal<RunPlan | null>(null);
  const runMeta = signal<RunMeta | null>(null);
  const usage = signal<Usage | null>(null);
  const settingsOpen = signal(false);
  const dataDir = signal("");
  const appVersion = signal("");
  const piDir = signal("");
  const legacyPiDir = signal("");
  const modelConfigError = signal<string | null>(null);
  const attachments = signal<ChatAttachment[]>([]);
  const nav = signal<NavPage>("chat");
  const inspectorOpen = signal(true);
  const notice = signal("");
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
  const teamRun = signal<TeamRunState | null>(null);
  const teamRunId = signal<string | null>(null);
  /** Conversation thread this team plan was handed off from (null = independent team task). */
  const teamSourceThread = signal<string | null>(null);
  /** Run that produced a chat plan, kept for the handoff payload. */
  const teamSourceRun = signal<string | null>(null);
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

  const teamRunning = () => !!(teamRun() && teamRun()!.running);
  const anyBusy = () => busy() || teamRunning();

  const modelSpec = (): { provider: string; id: string } | null => parseModelValue(model());
  const activeTaskKey = () => threadId() || selectedRun() || "";
  const selectedFile = () => selectedFiles()[activeTaskKey()] || null;
  const selectFile = (path: string | null) => {
    const task = activeTaskKey();
    if (!task) return;
    selectedFiles.update((map) => {
      const next = { ...map };
      if (path) next[task] = path;
      else delete next[task];
      return next;
    });
  };

  const filteredRuns = () => {
    const p = project();
    if (!p) return runs();
    return runs().filter((r) => r.projectId === p.id);
  };

  /** Runs grouped into conversation tasks (one task per thread). */
  const filteredTasks = () => groupTasks(filteredRuns());

  /** Clears detail signals for the current run without touching the turn list. */
  const clearRunDetail = (keepVerifyResult = false) => {
    events.set([]);
    files.set([]);
    report.set(null);
    verification.set([]);
    plan.set(null);
    runMeta.set(null);
    usage.set(null);
    if (!keepVerifyResult) verifyResult.set(null);
  };

  /** Clears the active run view shared by the chat and team views. */
  const clearRunState = (keepVerifyResult = false) => {
    currentRun.set(null);
    live.set(null);
    turns.set([]);
    clearRunDetail(keepVerifyResult);
  };

  const resetThread = () => {
    selectedRun.set(null);
    threadId.set(null);
    currentPrompt.set("");
    approvalPolicy.set("allow");
    model.set(settings().model || "auto");
    thinkingLevel.set(settings().thinkingLevel || "medium");
    clearRunState();
  };

  const applyDetail = (detail: RunDetail) => {
    events.set(detail.events || []);
    files.set(detail.files || []);
    report.set(detail.report || null);
    verification.set(detail.verification || []);
    plan.set(detail.plan || null);
    runMeta.set(detail.run || null);
    usage.set(detail.usage || null);
  };

  const resetTeam = () => {
    teamGoal.set("");
    teamPlanning.set(false);
    teamPlan.set(null);
    teamRun.set(null);
    teamRunId.set(null);
    teamSourceThread.set(null);
    teamSourceRun.set(null);
    teamApprovalPolicy.set("allow");
    teamModel.set(settings().model || "auto");
    teamThinkingLevel.set(settings().thinkingLevel || "medium");
  };

  return {
    projects, runs, models, providers, settings, project, model, approvalPolicy, thinkingLevel, draft, busy, currentRun, selectedRun,
    threadId, currentPrompt, turns, live, events, files, selectedFiles, selectedFile, selectFile, report, verification, plan, runMeta, usage,
    settingsOpen, dataDir, appVersion, piDir, legacyPiDir, modelConfigError, attachments, nav, inspectorOpen, notice, backendOk,
    knowledgeItems, experiences, knowledgeBusy, verifyBusy, verifyResult, expandedTools,
    pendingDelete, deleteBusy, deleteError,
    teamGoal, teamPlanning, teamPlan, teamMaxAgents, teamVerifyLevel, teamRun, teamRunId, teamSourceThread, teamSourceRun, teamApprovalPolicy,
    teamModel, teamThinkingLevel, teamAttachments,
    setNotice, teamRunning, anyBusy, modelSpec, filteredRuns, filteredTasks, clearRunDetail, clearRunState, resetThread, applyDetail, resetTeam,
  };
}

export type StoreCore = ReturnType<typeof createCore>;
