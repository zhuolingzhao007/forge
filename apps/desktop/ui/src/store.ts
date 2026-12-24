import { signal } from "nsh";
import { api } from "./api";
import { createAgents } from "./state/agents";
import { createApprovals } from "./state/approvals";
import { createAttachments } from "./state/attachments";
import { createChat } from "./state/chat";
import { createCore, type NavPage } from "./state/core";
import { createEngineering } from "./state/engineering";
import { createExport } from "./state/export";
import { createFiles } from "./state/files";
import { createGit } from "./state/git";
import { createMentions } from "./state/mentions";
import { createObservability } from "./state/observability";
import { createReview } from "./state/review";
import { createSettings } from "./state/settings";
import { createSkills } from "./state/skills";
import { createMission } from "./state/mission";
import { createKnowledge } from "./state/knowledge";
import { startTaskPolling } from "./state/polling";
import type { ContextManifest, LiveRun, MemoryInstruction, MemoryPlaybook, Project, VerificationItem } from "./types";

export type { NavPage };

/**
 * Composition root: builds the shared reactive core, injects domain slices
 * with explicit dependencies, wires cross-cutting actions, and exposes the
 * public `AppState` contract consumed by TSX components.
 */
export function createAppState() {
  const core = createCore();
  const agents = createAgents(core);
  const approvals = createApprovals(core);
  const attachments = createAttachments(core, core.attachments, core.busy);
  const settings = createSettings(core, { clearAttachments: attachments.clearAttachments });
  const requestPoll = () => {
    void pollLive();
  };
  const engineering = createEngineering(core);
  const files = createFiles(core);
  const git = createGit(core);
  const exportSlice = createExport(core);
  const review = createReview(core);
  const skills = createSkills(core);
  const mentions = createMentions();
  const observability = createObservability(core);
  let stashQueue: () => void = () => {};
  /** Switching projects invalidates the cached file tree, graph state and any file review. */
  const selectProject = (p: Project) => {
    const switching = core.project()?.id !== p.id;
    if (switching) stashQueue();
    settings.selectProject(p);
    if (switching) {
      files.resetProjectTree();
      files.closeFileReview();
      engineering.resetGraph();
      git.resetGit();
      review.resetReviews();
    }
  };
  const chat = createChat(core, {
    clearAttachments: attachments.clearAttachments,
    requestPoll,
    refreshRunLists: settings.refreshRunLists,
    selectProject,
  });
  stashQueue = chat.stashFollowUps;
  const mission = createMission(core);
  const knowledge = createKnowledge(core);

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
      const rid = core.currentRun();
      const selectedRunning = core.busy() && rid !== null && targetIds.includes(rid);
      if (selectedRunning) {
        const lv = runsMap[rid as string];
        if (lv) {
          const hadPending = !!(core.live()?.pendingApproval || core.live()?.pendingPlan || core.live()?.pendingQuestion);
          const hasPendingNow = !!(lv.pendingApproval || lv.pendingPlan || lv.pendingQuestion);
          if (hasPendingNow && !hadPending) core.approvalSideDismissed.set(false);
          core.live.set(lv);
          syncChatApprovalSidePanel(lv, hasPendingNow && !hadPending);
          if (!lv.running) {
            if (lv.status.includes("保存失败") || (lv.error || "").includes("结果保存失败")) {
              await chat.finishSaveFailure(rid as string, lv);
            } else {
              await chat.finishRun(rid as string);
            }
          }
        } else {
          await chat.finishRun(rid as string);
        }
      }
      for (const activeId of targetIds) {
        if (selectedRunning && activeId === rid) continue;
        const lv = runsMap[activeId];
        if (lv && lv.running && (lv.pendingApproval || lv.pendingQuestion)) {
          const thread = core.runs().find((r) => r.id === activeId)?.threadId || activeId;
          if (thread !== core.threadId()) {
            core.taskAlerts.update((map) => ({ ...map, [thread]: "needs_input" }));
          }
        }
        if (!lv || !lv.running) {
          if (lv && (lv.status.includes("保存失败") || (lv.error || "").includes("结果保存失败"))) {
            await chat.finishSaveFailure(activeId, lv);
          } else {
            await chat.finishRun(activeId);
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
    const hasPending = !!(lv.pendingApproval || lv.pendingPlan || lv.pendingQuestion);
    if (!hasPending) {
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

  const undoRun = async (runId: string, path?: string) => {
    try {
      const res = await api("/run/undo", path ? { runId, paths: [path] } : { runId });
      const restored = Number(res.restored || 0);
      const removed = Number(res.removed || 0);
      core.turns.update((list) =>
        list.map((t) =>
          t.runId === runId
            ? path
              ? {
                  ...t,
                  changes: t.changes.filter((c) => c.path !== path),
                  files: t.files.filter((f) => f.path !== path),
                }
              : { ...t, changes: [], files: [] }
            : t,
        ),
      );
      const detail = `恢复 ${restored} 个文件${removed > 0 ? `，删除 ${removed} 个新文件` : ""}`;
      review.resetReviews();
      core.setNotice(path ? `已撤销 ${path} 的修改（${detail}）` : `已撤销本轮修改（${detail}）`);
    } catch (err) {
      core.setNotice("撤销失败: " + String(err));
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

  const selectNav = (id: NavPage) => {
    core.nav.set(id);
    if (id !== "team") {
      core.approvalDetailOpen.set(false);
      core.approvalDetailItem.set(null);
    } else {
      mission.syncSideApprovalPanel();
    }
    if (id === "graph") void engineering.loadGraphSymbols();
    if (id === "git") void git.loadGitStatus();
    if (id === "team") {
      void mission.refreshMissions();
      if (core.selectedMissionId()) void mission.refreshActiveMission();
    }
  };

  const openCostRun = (runId?: string | null) => {
    settings.openSettings("cost");
    void observability.loadObservability(runId || undefined);
  };

  const openProject = async () => {
    stashQueue();
    files.resetProjectTree();
    files.closeFileReview();
    engineering.resetGraph();
    git.resetGit();
    review.resetReviews();
    await settings.openProject();
  };

  let verifyRequestSeq = 0;
  const runVerify = async (level: string) => {
    const p = core.project();
    if (!p) return;
    const runId = core.selectedRun() || "";
    const view = chat.viewVersion();
    const requestId = ++verifyRequestSeq;
    core.verifyBusy.set(true);
    core.setNotice("");
    try {
      const res = await api("/verify", { workspace: p.root, run_id: runId, level });
      const result = res.result || {};
      const item: VerificationItem = {
        outcome: result.outcome || "inconclusive",
        level: res.level || String(result.executed_level || level).toUpperCase(),
        result,
      };
      const stillMatches =
        chat.viewVersion() === view &&
        core.project()?.id === p.id &&
        (core.selectedRun() || "") === runId;
      if (!stillMatches) return;
      core.verification.update((list) => [...list, item]);
      core.verifyResult.set(item);
      if (runId) {
        core.turns.update((list) =>
          list.map((t) => (t.runId === runId ? { ...t, verification: item } : t)),
        );
      }
    } catch (err) {
      if (
        chat.viewVersion() === view &&
        core.project()?.id === p.id &&
        (core.selectedRun() || "") === runId
      ) {
        core.setNotice("验证失败: " + String(err));
      }
    } finally {
      if (requestId === verifyRequestSeq) core.verifyBusy.set(false);
    }
  };

  const setAgent = (value: string) => {
    core.agent.set(value);
  };
  const openOnboarding = () => {
    core.onboardingOpen.set(true);
  };

  void settings.refreshBootstrap();
  void mission.refreshMissions();
  void agents.loadAgents();
  void skills.loadSkills();
  startTaskPolling({
    tickMs: 260,
    pollRuns: pollLive,
    missionEveryTicks: 8,
    pollMission: () => {
      if (core.selectedMissionId()) return mission.refreshActiveMission();
    },
  });

  const newTaskOrMission = () => {
    if (core.nav() === "team") {
      mission.newMission();
      return;
    }
    chat.newTask();
  };

  return {
    // signals
    projects: core.projects, runs: core.runs, models: core.models, providers: core.providers,
    settings: core.settings, project: core.project, model: core.model, thinkingLevel: core.thinkingLevel, agent: core.agent, approvalPolicy: core.approvalPolicy, draft: core.draft, busy: core.busy,
    agents: agents.agents, agentsLoaded: agents.agentsLoaded, loadAgents: agents.loadAgents, setAgent,
    approvalRules: approvals.approvalRules, approvalRulesBusy: approvals.approvalRulesBusy,
    loadApprovalRules: approvals.loadApprovalRules, clearApprovalRules: approvals.clearApprovalRules,
    onboardingOpen: core.onboardingOpen, openOnboarding, completeOnboarding: settings.completeOnboarding,
    currentRun: core.currentRun, selectedRun: core.selectedRun, threadId: core.threadId,
    currentPrompt: core.currentPrompt, turns: core.turns, followUps: core.followUps, live: core.live, activeRuns: core.activeRuns, liveRuns: core.liveRuns, events: core.events, toolCalls: core.toolCalls,
    files: core.files, report: core.report, verification: core.verification, plan: core.plan,
    runMeta: core.runMeta, usage: core.usage, contextUsage: core.contextUsage, settingsOpen: core.settingsOpen, settingsSection: core.settingsSection,
    openSettings: settings.openSettings, settingsSaving: settings.settingsSaving, settingsSaveError: settings.settingsSaveError,
    clearSettingsSaveError: settings.clearSettingsSaveError, dataDir: core.dataDir,
    appVersion: core.appVersion, piDir: core.piDir, legacyPiDir: core.legacyPiDir,
    modelConfigError: core.modelConfigError, attachments: core.attachments, nav: core.nav,
    rightPanelClosed: core.rightPanelClosed, toggleRightPanel: core.toggleRightPanel,

    inspectorTab: core.inspectorTab, inspectorTabChosen: core.inspectorTabChosen,
    approvalDetailOpen: core.approvalDetailOpen, approvalSideDismissed: core.approvalSideDismissed, approvalDetailItem: core.approvalDetailItem,
    pendingDeleteMission: core.pendingDeleteMission,
    projectTree: core.projectTree, projectTreeBusy: core.projectTreeBusy, projectTreeError: core.projectTreeError,
    projectTreeTruncated: core.projectTreeTruncated, treeExpanded: core.treeExpanded,
    reviewPath: core.reviewPath, reviewContent: core.reviewContent, reviewBinary: core.reviewBinary,
    reviewTruncated: core.reviewTruncated, reviewError: core.reviewError, reviewLoading: core.reviewLoading,
    notice: core.notice, setNotice: core.setNotice, taskAlerts: core.taskAlerts, backendOk: core.backendOk,
    knowledgeItems: core.knowledgeItems, experiences: core.experiences, knowledgeBusy: core.knowledgeBusy,
    knowledgeInstructions: knowledge.knowledgeInstructions, knowledgeManifest: knowledge.knowledgeManifest, memoryPlaybook: knowledge.memoryPlaybook,
    verifyBusy: core.verifyBusy, verifyResult: core.verifyResult, expandedTools: core.expandedTools,
    pendingDelete: core.pendingDelete, deleteBusy: core.deleteBusy, deleteError: core.deleteError,
    missions: core.missions, selectedMissionId: core.selectedMissionId, missionDetail: core.missionDetail, missionTrace: core.missionTrace, missionEvents: core.missionEvents,
    missionConfirmMode: core.missionConfirmMode, missionAttemptTools: core.missionAttemptTools,
    // mission control
    refreshMissions: mission.refreshMissions, createMission: mission.createMission,
    askDeleteMission: mission.askDeleteMission, cancelDeleteMission: mission.cancelDeleteMission,
    confirmDeleteMission: mission.confirmDeleteMission, syncSideApprovalPanel: mission.syncSideApprovalPanel,
    syncChatApprovalSidePanel,
    createMissionFromPlan: mission.createMissionFromPlan, openMission: mission.openMission,
    refreshActiveMission: mission.refreshActiveMission, startMission: mission.startMission,
    pauseMission: mission.pauseMission, resumeMission: mission.resumeMission,
    cancelMission: mission.cancelMission, sendMissionMessage: mission.sendMessage, answerInbox: mission.answerInbox,
    answerPlanChange: mission.answerPlanChange, setMissionConfirmMode: mission.setConfirmMode,
    loadMissionAttemptTools: mission.loadAttemptTools,
    steerAttempt: mission.steerAttempt, takeoverAttempt: mission.takeoverAttempt, handbackAttempt: mission.handbackAttempt, rollbackMission: mission.rollbackMission,
    archiveMission: mission.archiveMission, forkMission: mission.forkMission, adoptFork: mission.adoptFork, newMission: mission.newMission,
    // selectors
    anyBusy: core.anyBusy, filteredTasks: core.filteredTasks, unifiedTasks: core.unifiedTasks, modelSpec: core.modelSpec,
    // settings & projects
    refreshBootstrap: settings.refreshBootstrap, saveSettings: settings.saveSettings, setModel: settings.setModel,
    setThinkingLevel: settings.setThinkingLevel,
    selectProject, openProject, openPath: settings.openPath,
    openProjectFile: settings.openProjectFile,
    // project files & review overlay
    selectInspectorTab: files.selectInspectorTab, loadProjectTree: files.loadProjectTree,
    openFileReview: files.openFileReview, closeFileReview: files.closeFileReview,
    openReviewInEditor: files.openReviewInEditor,
    refreshModels: settings.refreshModels, saveProvider: settings.saveProvider,
    deleteProvider: settings.deleteProvider, importLegacyProviders: settings.importLegacyProviders,
    toggleTheme: settings.toggleTheme,
    mcpServers: settings.mcpServers, mcpError: settings.mcpError, mcpBusy: settings.mcpBusy, loadMcpServers: settings.loadMcpServers,
    saveMcpServer: settings.saveMcpServer, deleteMcpServer: settings.deleteMcpServer,
    toggleMcpServer: settings.toggleMcpServer, testMcpServer: settings.testMcpServer,
    testMcpDraft: settings.testMcpDraft, importMcpServers: settings.importMcpServers,
    approvalOverview: settings.approvalOverview, approvalOverviewBusy: settings.approvalOverviewBusy,
    approvalOverviewError: settings.approvalOverviewError, loadApprovalOverview: settings.loadApprovalOverview,
    mutateApprovalOverview: settings.mutateApprovalOverview,
    contextIndexStats: settings.contextIndexStats, contextIndexBusy: settings.contextIndexBusy,
    contextIndexError: settings.contextIndexError, loadContextIndexStats: settings.loadContextIndexStats,
    purgeContextIndex: settings.purgeContextIndex,
    systemInfo: settings.systemInfo, systemInfoBusy: settings.systemInfoBusy,
    systemInfoError: settings.systemInfoError, loadSystemInfo: settings.loadSystemInfo,
    // chat
    loadRun: chat.loadRun, send: chat.send, retry: chat.retry, cancel: chat.cancel, newTask: newTaskOrMission,
    queueFollowUp: chat.queueFollowUp, removeFollowUp: chat.removeFollowUp,
    setApprovalPolicy: chat.setApprovalPolicy, compactContext: chat.compactContext,
    resumeInterrupted: chat.resumeInterrupted,
    forkFromTurn: chat.forkFromTurn,
    askDeleteTask: chat.askDeleteTask, cancelDeleteTask: chat.cancelDeleteTask, confirmDeleteTask: chat.confirmDeleteTask,
    // attachments
    pickFiles: attachments.pickFiles, pickImages: attachments.pickImages,
    handlePaste: attachments.handlePaste, pasteClipboard: attachments.pasteClipboard,
    removeAttachment: attachments.removeAttachment,
    // engineering / evolution / lab
    snapshots: engineering.snapshots, layers: engineering.layers, selectedLayerId: engineering.selectedLayerId,
    layerDiff: engineering.layerDiff, fabricBusy: engineering.fabricBusy,
    graphQuery: engineering.graphQuery, graphResults: engineering.graphResults,
    graphResultsTruncated: engineering.graphResultsTruncated, graphListBusy: engineering.graphListBusy,
    graphContext: engineering.graphContext, graphImpact: engineering.graphImpact,
    graphTab: engineering.graphTab, graphDepth: engineering.graphDepth, graphBusy: engineering.graphBusy,
    opportunities: engineering.opportunities, proposals: engineering.proposals,
    experiments: engineering.experiments, activeRevisions: engineering.activeRevisions,
    promotions: engineering.promotions, evolutionBusy: engineering.evolutionBusy,
    evolutionInsights: engineering.evolutionInsights,
    evolutionInsightsBusy: engineering.evolutionInsightsBusy,
    evolutionInsightsApplied: engineering.evolutionInsightsApplied,
    evolutionViewScope: engineering.evolutionViewScope,
    insightsScope: engineering.insightsScope,
    effectiveness: engineering.effectiveness, experimentSamples: engineering.experimentSamples,
    evolutionSelectedId: engineering.evolutionSelectedId, selectEvolutionProposal: engineering.selectEvolutionProposal,
    evolutionFilter: engineering.evolutionFilter, evolutionUseModel: engineering.evolutionUseModel,
    evolutionOverrideTarget: engineering.evolutionOverrideTarget,
    evolutionOverrideReason: engineering.evolutionOverrideReason,
    evolutionSampleDraft: engineering.evolutionSampleDraft,
    labCandidates: engineering.labCandidates, labBundles: engineering.labBundles,
    labActive: engineering.labActive, labBusy: engineering.labBusy,
    loadFabric: engineering.loadFabric, forkLayer: engineering.forkLayer,
    selectLayer: engineering.selectLayer, writeLayerFile: engineering.writeLayerFile,
    materializeLayer: engineering.materializeLayer,
    gitStatus: git.gitStatus, gitBusy: git.gitBusy, gitError: git.gitError,
    gitSelectedPath: git.gitSelectedPath, gitDiff: git.gitDiff, gitDiffBusy: git.gitDiffBusy,
    gitCommitMessage: git.gitCommitMessage, gitCommitBusy: git.gitCommitBusy,
    gitTab: git.gitTab, gitBranches: git.gitBranches, gitBranchesBusy: git.gitBranchesBusy,
    gitLog: git.gitLog, gitLogBusy: git.gitLogBusy,
    gitSelectedCommit: git.gitSelectedCommit, gitCommitDetail: git.gitCommitDetail,
    gitCommitDetailBusy: git.gitCommitDetailBusy,
    gitSelectedBranch: git.gitSelectedBranch, gitNewBranch: git.gitNewBranch,
    gitBranchBusy: git.gitBranchBusy,
    gitDiscardConfirm: git.gitDiscardConfirm, gitDiscardBusy: git.gitDiscardBusy,
    gitSyncBusy: git.gitSyncBusy,
    gitAiBusy: git.gitAiBusy, gitAiReview: git.gitAiReview,
    gitAiReviewScope: git.gitAiReviewScope, gitAiExplanation: git.gitAiExplanation,
    gitAiExplainKind: git.gitAiExplainKind,
    loadGitStatus: git.loadGitStatus, loadGitBranches: git.loadGitBranches,
    loadGitLog: git.loadGitLog, openGitTab: git.openGitTab,
    selectGitFile: git.selectGitFile,
    stageGitPath: git.stageGitPath, stageAllGit: git.stageAllGit, commitGit: git.commitGit,
    selectGitCommit: git.selectGitCommit, switchGitBranch: git.switchGitBranch,
    createGitBranch: git.createGitBranch,
    requestDiscardGit: git.requestDiscardGit, cancelDiscardGit: git.cancelDiscardGit,
    discardGitPath: git.discardGitPath, syncGit: git.syncGit, resetGit: git.resetGit,
    generateGitCommitMessage: git.generateGitCommitMessage, reviewGitDiff: git.reviewGitDiff,
    setGitReviewScope: git.setGitReviewScope, clearGitAiReview: git.clearGitAiReview,
    explainGitFile: git.explainGitFile, explainGitCommit: git.explainGitCommit,
    clearGitAiExplanation: git.clearGitAiExplanation,
    hunkReviews: review.hunkReviews, hunkStateFor: review.hunkStateFor,
    loadRunHunks: review.loadRunHunks, revertRunHunk: review.revertRunHunk,
    runSteps: review.runSteps, runStepsBusy: review.runStepsBusy,
    loadRunSteps: review.loadRunSteps, rollbackRunStep: review.rollbackRunStep,
    skills: skills.skills, skillsBusy: skills.skillsBusy, skillsSelectedId: skills.skillsSelectedId,
    selectSkill: skills.selectSkill, loadSkills: skills.loadSkills,
    saveSkill: skills.saveSkill, deleteSkill: skills.deleteSkill,
    mentionResults: mentions.mentionResults, searchMentions: mentions.searchMentions,
    clearMentions: mentions.clearMentions,
    observability: observability.observability, observabilityBusy: observability.observabilityBusy,
    loadObservability: observability.loadObservability, refreshObservability: observability.refreshObservability,
    exportOpen: exportSlice.exportOpen, exportData: exportSlice.exportData, exportBusy: exportSlice.exportBusy,
    openExport: exportSlice.openExport, setExportFormat: exportSlice.setExportFormat,
    saveExport: exportSlice.saveExport, closeExport: exportSlice.closeExport,
    loadGraphSymbols: engineering.loadGraphSymbols, searchGraphSymbols: engineering.searchGraphSymbols,
    setGraphQuery: engineering.setGraphQuery, selectGraphSymbol: engineering.selectGraphSymbol,
    runGraphImpact: engineering.runGraphImpact, setGraphTab: engineering.setGraphTab,
    setGraphDepth: engineering.setGraphDepth, resetGraph: engineering.resetGraph,
    loadEvolution: engineering.loadEvolution, scanOpportunities: engineering.scanOpportunities,
    autoEvolve: engineering.autoEvolve,
    analyzeEvolutionInsights: engineering.analyzeEvolutionInsights,
    applyEvolutionInsight: engineering.applyEvolutionInsight,
    applyAllEvolutionInsights: engineering.applyAllEvolutionInsights,
    clearEvolutionInsights: engineering.clearEvolutionInsights,
    setEvolutionViewScope: engineering.setEvolutionViewScope,
    setInsightsScope: engineering.setInsightsScope,
    insightScopeModeOf: engineering.insightScopeModeOf,
    setInsightScope: engineering.setInsightScope,
    promoteProposal: engineering.promoteProposal, rejectProposal: engineering.rejectProposal,
    rollbackTarget: engineering.rollbackTarget, loadLab: engineering.loadLab,
    beginOverride: engineering.beginOverride, cancelOverride: engineering.cancelOverride,
    sendProposalToLab: engineering.sendProposalToLab,
    setEvolutionFilter: engineering.setEvolutionFilter, setEvolutionUseModel: engineering.setEvolutionUseModel,
    setEvolutionOverrideReason: engineering.setEvolutionOverrideReason,
    createEvolutionExperiment: engineering.createEvolutionExperiment,
    beginEvolutionSample: engineering.beginEvolutionSample, updateEvolutionSampleDraft: engineering.updateEvolutionSampleDraft,
    cancelEvolutionSample: engineering.cancelEvolutionSample, recordEvolutionSample: engineering.recordEvolutionSample,
    compareEvolutionExperiment: engineering.compareEvolutionExperiment,
    createLabCandidate: engineering.createLabCandidate,
    promoteBundle: engineering.promoteBundle, rollbackBundle: engineering.rollbackBundle,
    evolutionJobs: engineering.evolutionJobs, evolutionLevelFilter: engineering.evolutionLevelFilter,
    codeActiveBundle: engineering.codeActiveBundle, codeBundles: engineering.codeBundles,
    codeDesktopUiActive: engineering.codeDesktopUiActive,
    defaultForgeRepo: engineering.defaultForgeRepo, defaultReplayFixtureDir: engineering.defaultReplayFixtureDir,
    codeNotice: engineering.codeNotice,
    loadCodeBootstrap: engineering.loadCodeBootstrap, trackEvolutionJob: engineering.trackEvolutionJob,
    startReplayExperiment: engineering.startReplayExperiment, draftCodePatch: engineering.draftCodePatch,
    proposeCodePatch: engineering.proposeCodePatch, startCodeBuildEval: engineering.startCodeBuildEval,
    startCodeAgentReplay: engineering.startCodeAgentReplay, promoteCodeBundle: engineering.promoteCodeBundle,
    rollbackCodeBundle: engineering.rollbackCodeBundle, proposeRuntimeConfig: engineering.proposeRuntimeConfig,
    setEvolutionLevelFilter: engineering.setEvolutionLevelFilter,
    // approvals, navigation, knowledge, verification
    approve, answerQuestion, decidePlan, undoRun, selectNav, openCostRun, runVerify,
    loadKnowledge: knowledge.loadKnowledge, addKnowledge: knowledge.addKnowledge, updateKnowledge: knowledge.updateKnowledge,
    deleteKnowledge: knowledge.deleteKnowledge, toggleKnowledge: knowledge.toggleKnowledge, setExperienceStatus: knowledge.setExperienceStatus,
    knowledgeFromExperience: knowledge.knowledgeFromExperience, curateMemory: knowledge.curateMemory,
  };
}

export type AppState = ReturnType<typeof createAppState>;
