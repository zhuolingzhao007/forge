import { api } from "./api";
import { createAttachments } from "./state/attachments";
import { createChat } from "./state/chat";
import { createCore, type NavPage } from "./state/core";
import { createEngineering } from "./state/engineering";
import { createFiles } from "./state/files";
import { createSettings } from "./state/settings";
import { createTeam } from "./state/team";
import type { LiveRun, Project, TeamRunState, VerificationItem } from "./types";

export type { NavPage };

/**
 * Composition root: builds the shared reactive core, injects domain slices
 * with explicit dependencies, wires cross-cutting actions, and exposes the
 * public `AppState` contract consumed by TSX components.
 */
export function createAppState() {
  const core = createCore();
  const attachments = createAttachments(core);
  const teamBundle = createAttachments(core, core.teamAttachments, () => core.anyBusy() || core.teamPlanning());
  const clearTeamAttachments = teamBundle.clearAttachments;
  const settings = createSettings(core, { clearAttachments: attachments.clearAttachments, clearTeamAttachments });
  const requestPoll = () => {
    void pollLive();
  };
  const engineering = createEngineering(core);
  const files = createFiles(core);
  /** Switching projects invalidates the cached file tree, graph state and any file review. */
  const selectProject = (p: Project) => {
    const switching = core.project()?.id !== p.id && !core.anyBusy();
    settings.selectProject(p);
    if (switching) {
      files.resetProjectTree();
      files.closeFileReview();
      engineering.resetGraph();
    }
  };
  const chat = createChat(core, {
    clearAttachments: attachments.clearAttachments,
    requestPoll,
    refreshRunLists: settings.refreshRunLists,
    selectProject,
  });
  const team = createTeam(core, {
    clearTeamAttachments,
    requestPoll,
    refreshRunLists: settings.refreshRunLists,
  });

  let polling = false;
  async function pollLive() {
    if ((!core.busy() && !core.teamRunning()) || polling) return;
    polling = true;
    try {
      const data = await api("/live");
      if (core.busy() && core.currentRun()) {
        const rid = core.currentRun() as string;
        const lv = (data.runs || {})[rid] as LiveRun | undefined;
        if (lv) {
          core.live.set(lv);
          if (!lv.running) await chat.finishRun(rid);
        }
      }
      const trid = core.teamRunId() || (core.teamRun() ? core.teamRun()!.runId : null);
      if (trid) {
        const tv = (data.teams || {})[trid] as TeamRunState | undefined;
        if (tv) {
          core.teamRun.set(tv);
          if (!tv.running) await team.finishTeamRun(trid);
        }
      }
    } catch {
      // backend may be restarting the agent thread
    } finally {
      polling = false;
    }
  }

  const approve = async (id: string, allow: boolean) => {
    try {
      await api("/approve", { id, allow });
      core.live.update((lv) => (lv && lv.pendingApproval && lv.pendingApproval.id === id ? { ...lv, pendingApproval: null } : lv));
      core.teamRun.update((tr) => {
        if (!tr) return tr;
        return {
          ...tr,
          tasks: tr.tasks.map((t) => {
            const rest = (t.pendingApprovals || []).filter((p) => p.id !== id);
            return {
              ...t,
              pendingApprovals: rest,
              status: t.status === "waiting_approval" && rest.length === 0 ? "running" : t.status,
            };
          }),
        };
      });
    } catch (err) {
      core.setNotice("审批失败: " + String(err));
    }
  };

  const loadKnowledge = async () => {
    try {
      const p = core.project();
      const data = await api("/knowledge", { project_id: p ? p.id : undefined });
      core.knowledgeItems.set(data.items || []);
      core.experiences.set(data.experiences || []);
    } catch (err) {
      core.setNotice("读取知识库失败: " + String(err));
    }
  };

  const addKnowledge = async (kind: string, title: string, content: string): Promise<boolean> => {
    if (!title.trim() || !content.trim()) {
      core.setNotice("标题和内容不能为空");
      return false;
    }
    core.knowledgeBusy.set(true);
    try {
      const p = core.project();
      await api("/knowledge_add", { project_id: p ? p.id : undefined, kind, title, content });
      await loadKnowledge();
      core.setNotice("已添加到知识库");
      return true;
    } catch (err) {
      core.setNotice("添加知识失败: " + String(err));
      return false;
    } finally {
      core.knowledgeBusy.set(false);
    }
  };

  const selectNav = (id: NavPage) => {
    core.nav.set(id);
    if (id === "knowledge") void loadKnowledge();
    if (id === "graph") void engineering.loadGraphSymbols();
    if (id === "fabric") void engineering.loadFabric();
    if (id === "evolution") void engineering.loadEvolution();
    if (id === "lab") void engineering.loadLab();
  };

  const openProject = async () => {
    files.resetProjectTree();
    files.closeFileReview();
    engineering.resetGraph();
    await settings.openProject();
  };

  const runVerify = async (level: string) => {
    const p = core.project();
    if (!p || core.verifyBusy()) return;
    core.verifyBusy.set(true);
    core.setNotice("");
    try {
      const res = await api("/verify", { workspace: p.root, run_id: core.selectedRun() || "", level });
      const result = res.result || {};
      const item: VerificationItem = {
        outcome: result.outcome || "inconclusive",
        level: res.level || String(result.executed_level || level).toUpperCase(),
        result,
      };
      core.verification.update((list) => [...list, item]);
      core.verifyResult.set(item);
      core.turns.update((list) => {
        const copy = list.slice();
        const idx = copy.length - 1;
        if (idx >= 0) copy[idx] = { ...copy[idx], verification: item };
        return copy;
      });
    } catch (err) {
      core.setNotice("验证失败: " + String(err));
    } finally {
      core.verifyBusy.set(false);
    }
  };

  void settings.refreshBootstrap();
  setInterval(() => {
    void pollLive();
  }, 260);

  return {
    // signals
    projects: core.projects, runs: core.runs, models: core.models, providers: core.providers,
    settings: core.settings, project: core.project, model: core.model, thinkingLevel: core.thinkingLevel, approvalPolicy: core.approvalPolicy, draft: core.draft, busy: core.busy,
    currentRun: core.currentRun, selectedRun: core.selectedRun, threadId: core.threadId,
    currentPrompt: core.currentPrompt, turns: core.turns, followUps: core.followUps, live: core.live, events: core.events, toolCalls: core.toolCalls,
    files: core.files, report: core.report, verification: core.verification, plan: core.plan,
    runMeta: core.runMeta, usage: core.usage, settingsOpen: core.settingsOpen, dataDir: core.dataDir,
    appVersion: core.appVersion, piDir: core.piDir, legacyPiDir: core.legacyPiDir,
    modelConfigError: core.modelConfigError, attachments: core.attachments, nav: core.nav,
    inspectorOpen: core.inspectorOpen, inspectorTab: core.inspectorTab,
    projectTree: core.projectTree, projectTreeBusy: core.projectTreeBusy, projectTreeError: core.projectTreeError,
    projectTreeTruncated: core.projectTreeTruncated, treeExpanded: core.treeExpanded,
    reviewPath: core.reviewPath, reviewContent: core.reviewContent, reviewBinary: core.reviewBinary,
    reviewTruncated: core.reviewTruncated, reviewError: core.reviewError, reviewLoading: core.reviewLoading,
    notice: core.notice, backendOk: core.backendOk,
    knowledgeItems: core.knowledgeItems, experiences: core.experiences, knowledgeBusy: core.knowledgeBusy,
    verifyBusy: core.verifyBusy, verifyResult: core.verifyResult, expandedTools: core.expandedTools,
    pendingDelete: core.pendingDelete, deleteBusy: core.deleteBusy, deleteError: core.deleteError,
    teamGoal: core.teamGoal, teamPlanning: core.teamPlanning, teamPlan: core.teamPlan,
    teamMaxAgents: core.teamMaxAgents, teamVerifyLevel: core.teamVerifyLevel, teamRun: core.teamRun,
    teamRunId: core.teamRunId, teamApprovalPolicy: core.teamApprovalPolicy,
    teamModel: core.teamModel, teamThinkingLevel: core.teamThinkingLevel, teamAttachments: core.teamAttachments,
    // selectors
    teamRunning: core.teamRunning, anyBusy: core.anyBusy, filteredTasks: core.filteredTasks, modelSpec: core.modelSpec,
    // team
    generateTeamPlan: team.generateTeamPlan, usePlanForTeam: team.usePlanForTeam, startTeam: team.startTeam,
    cancelTeam: team.cancelTeam, resetTeamForm: team.resetTeamForm,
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
    // chat
    loadRun: chat.loadRun, send: chat.send, retry: chat.retry, cancel: chat.cancel, newTask: chat.newTask,
    queueFollowUp: chat.queueFollowUp, removeFollowUp: chat.removeFollowUp,
    setApprovalPolicy: chat.setApprovalPolicy,
    askDeleteTask: chat.askDeleteTask, cancelDeleteTask: chat.cancelDeleteTask, confirmDeleteTask: chat.confirmDeleteTask,
    // attachments
    pickFiles: attachments.pickFiles, pickImages: attachments.pickImages,
    handlePaste: attachments.handlePaste, pasteClipboard: attachments.pasteClipboard,
    removeAttachment: attachments.removeAttachment,
    teamPickFiles: teamBundle.pickFiles, teamPickImages: teamBundle.pickImages,
    teamHandlePaste: teamBundle.handlePaste, teamPasteClipboard: teamBundle.pasteClipboard,
    removeTeamAttachment: teamBundle.removeAttachment,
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
    labCandidates: engineering.labCandidates, labBundles: engineering.labBundles,
    labActive: engineering.labActive, labBusy: engineering.labBusy,
    loadFabric: engineering.loadFabric, forkLayer: engineering.forkLayer,
    selectLayer: engineering.selectLayer, writeLayerFile: engineering.writeLayerFile,
    materializeLayer: engineering.materializeLayer,
    loadGraphSymbols: engineering.loadGraphSymbols, searchGraphSymbols: engineering.searchGraphSymbols,
    setGraphQuery: engineering.setGraphQuery, selectGraphSymbol: engineering.selectGraphSymbol,
    runGraphImpact: engineering.runGraphImpact, setGraphTab: engineering.setGraphTab,
    setGraphDepth: engineering.setGraphDepth, resetGraph: engineering.resetGraph,
    loadEvolution: engineering.loadEvolution, scanOpportunities: engineering.scanOpportunities,
    autoEvolve: engineering.autoEvolve,
    promoteProposal: engineering.promoteProposal, rejectProposal: engineering.rejectProposal,
    rollbackTarget: engineering.rollbackTarget, loadLab: engineering.loadLab,
    createLabCandidate: engineering.createLabCandidate,
    promoteBundle: engineering.promoteBundle, rollbackBundle: engineering.rollbackBundle,
    // approvals, navigation, knowledge, verification
    approve, selectNav, loadKnowledge, addKnowledge, runVerify,
  };
}

export type AppState = ReturnType<typeof createAppState>;
