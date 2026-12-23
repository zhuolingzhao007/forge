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
import { createTeam } from "./state/team";
import type { ContextManifest, LiveRun, MemoryInstruction, MemoryPlaybook, Project, TeamRunState, VerificationItem } from "./types";

export type { NavPage };

/**
 * Composition root: builds the shared reactive core, injects domain slices
 * with explicit dependencies, wires cross-cutting actions, and exposes the
 * public `AppState` contract consumed by TSX components.
 */
export function createAppState() {
  const core = createCore();
  const knowledgeInstructions = signal<MemoryInstruction[]>([]);
  const knowledgeManifest = signal<ContextManifest | null>(null);
  const memoryPlaybook = signal<MemoryPlaybook | null>(null);
  const agents = createAgents(core);
  const approvals = createApprovals(core);
  const attachments = createAttachments(core, core.attachments, core.busy);
  const teamBundle = createAttachments(core, core.teamAttachments, () => core.teamRunning() || core.teamPlanning());
  const clearTeamAttachments = teamBundle.clearAttachments;
  const settings = createSettings(core, { clearAttachments: attachments.clearAttachments, clearTeamAttachments });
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
  const team = createTeam(core, {
    clearTeamAttachments,
    requestPoll,
    refreshRunLists: settings.refreshRunLists,
  });

  let polling = false;
  async function pollLive() {
    if ((core.activeRuns().length === 0 && !core.teamRunning()) || polling) return;
    polling = true;
    try {
      const data = await api("/live");
      const runsMap = (data.runs || {}) as Record<string, LiveRun>;
      core.liveRuns.set(runsMap);
      const rid = core.currentRun();
      const selectedRunning = core.busy() && rid !== null;
      if (selectedRunning) {
        const lv = runsMap[rid as string];
        if (lv) {
          core.live.set(lv);
          if (!lv.running) await chat.finishRun(rid as string);
        } else {
          await chat.finishRun(rid as string);
        }
      }
      for (const activeId of core.activeRuns().slice()) {
        if (selectedRunning && activeId === rid) continue;
        const lv = runsMap[activeId];
        if (lv && lv.running && (lv.pendingApproval || lv.pendingQuestion)) {
          const thread = core.runs().find((r) => r.id === activeId)?.threadId || activeId;
          if (thread !== core.threadId()) {
            core.taskAlerts.update((map) => ({ ...map, [thread]: "needs_input" }));
          }
        }
        if (!lv || !lv.running) await chat.finishRun(activeId);
      }
      const trid = core.teamActiveRunId() || core.teamRunId() || (core.teamRun() ? core.teamRun()!.runId : null);
      if (trid) {
        const tv = (data.teams || {})[trid] as TeamRunState | undefined;
        if (tv) {
          core.activeTeamRun.set(tv);
          if (!core.teamActiveRunId()) core.teamActiveRunId.set(trid);
          const viewingTeam = core.teamRunId() === trid && core.teamRun() !== null;
          if (viewingTeam) core.teamRun.set(tv);
          if (tv.running) {
            const waiting = tv.tasks.some((t) => (t.pendingApprovals || []).length > 0 || !!t.pendingQuestion);
            if (!viewingTeam && waiting) {
              core.taskAlerts.update((map) => ({ ...map, [trid]: "needs_input" }));
            }
          } else {
            await team.finishTeamRun(trid);
          }
        }
      }
    } catch {
      // backend may be restarting the agent thread
    } finally {
      polling = false;
    }
  }

  const approve = async (id: string, allow: boolean, remember = false) => {
    try {
      await api("/approve", { id, allow, remember });
      if (allow && remember) core.setNotice("已批准并记住，本次对话后续同类操作将自动允许");
      core.live.update((lv) => (lv && lv.pendingApproval && lv.pendingApproval.id === id ? { ...lv, pendingApproval: null } : lv));
      const clearPending = (tr: TeamRunState | null) => {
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
      };
      core.teamRun.update(clearPending);
      core.activeTeamRun.update(clearPending);
    } catch (err) {
      core.setNotice("审批失败: " + String(err));
    }
  };

  const decidePlan = async (id: string, approved: boolean, feedback: string) => {
    try {
      await api("/plan/decide", { id, approved, feedback });
      core.live.update((lv) => (lv && lv.pendingPlan && lv.pendingPlan.id === id ? { ...lv, pendingPlan: null } : lv));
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
      const clearTeamQuestion = (tr: TeamRunState | null) => {
        if (!tr) return tr;
        return {
          ...tr,
          tasks: tr.tasks.map((t) => (t.pendingQuestion && t.pendingQuestion.id === id ? { ...t, pendingQuestion: null } : t)),
        };
      };
      core.teamRun.update(clearTeamQuestion);
      core.activeTeamRun.update(clearTeamQuestion);
    } catch (err) {
      core.setNotice("回答失败: " + String(err));
    }
  };

  const loadKnowledge = async () => {
    try {
      const p = core.project();
      const data = await api("/knowledge", { project_id: p ? p.id : undefined });
      core.knowledgeItems.set(data.items || []);
      core.experiences.set(data.experiences || []);
      knowledgeInstructions.set(data.instructions || []);
      knowledgeManifest.set(data.lastManifest || null);
      memoryPlaybook.set(data.playbook || null);
    } catch (err) {
      core.setNotice("读取记忆失败: " + String(err));
    }
  };

  const knowledgePayload = (scope: "project" | "global") => {
    const p = core.project();
    return scope === "project" && p ? p.id : null;
  };

  const addKnowledge = async (
    kind: string,
    title: string,
    content: string,
    scope: "project" | "global" = "project",
  ): Promise<boolean> => {
    if (!title.trim() || !content.trim()) {
      core.setNotice("标题和内容不能为空");
      return false;
    }
    core.knowledgeBusy.set(true);
    try {
      await api("/knowledge_add", {
        project_id: knowledgePayload(scope),
        kind,
        title,
        content,
      });
      await loadKnowledge();
      core.setNotice("已保存知识");
      return true;
    } catch (err) {
      core.setNotice("保存知识失败: " + String(err));
      return false;
    } finally {
      core.knowledgeBusy.set(false);
    }
  };

  const updateKnowledge = async (
    id: string,
    kind: string,
    title: string,
    content: string,
    scope: "project" | "global",
  ): Promise<boolean> => {
    if (!title.trim() || !content.trim()) {
      core.setNotice("标题和内容不能为空");
      return false;
    }
    core.knowledgeBusy.set(true);
    try {
      await api("/knowledge_update", {
        id,
        project_id: knowledgePayload(scope),
        kind,
        title,
        content,
      });
      await loadKnowledge();
      core.setNotice("已更新知识");
      return true;
    } catch (err) {
      core.setNotice("更新知识失败: " + String(err));
      return false;
    } finally {
      core.knowledgeBusy.set(false);
    }
  };

  const deleteKnowledge = async (id: string): Promise<void> => {
    try {
      await api("/knowledge_delete", { id });
      await loadKnowledge();
      core.setNotice("已删除知识");
    } catch (err) {
      core.setNotice("删除知识失败: " + String(err));
    }
  };

  const toggleKnowledge = async (id: string, enabled: boolean): Promise<void> => {
    try {
      await api("/knowledge_toggle", { id, enabled });
      await loadKnowledge();
      core.setNotice(enabled ? "已启用知识" : "已停用知识");
    } catch (err) {
      core.setNotice("切换知识状态失败: " + String(err));
    }
  };

  const setExperienceStatus = async (id: string, status: "active" | "deprecated"): Promise<void> => {
    try {
      await api("/experience_status", { id, status });
      await loadKnowledge();
      core.setNotice(status === "active" ? "已启用经验" : "已停用经验");
    } catch (err) {
      core.setNotice("切换经验状态失败: " + String(err));
    }
  };

  const curateMemory = async (): Promise<void> => {
    const p = core.project();
    if (!p) {
      core.setNotice("请先在对话页选择项目，再整理记忆");
      return;
    }
    core.knowledgeBusy.set(true);
    try {
      const res = await api("/memory/curate", {
        project_id: p.id,
        use_model: true,
      });
      const proposalId = String(res.proposal?.id || "");
      const fallback = res.used_model ? "（模型整理）" : res.model_error ? "（模型回退：规则整理）" : "（规则整理）";
      core.setNotice("已生成记忆手册候选 " + proposalId.slice(0, 8) + fallback + "，可在「进化中心」审批");
      await loadKnowledge();
    } catch (err) {
      core.setNotice("整理记忆失败: " + String(err));
    } finally {
      core.knowledgeBusy.set(false);
    }
  };

  const knowledgeFromExperience = async (id: string): Promise<void> => {
    try {
      const p = core.project();
      const res = await api("/knowledge/from_experience", {
        experience_id: id,
        project_id: p ? p.id : null,
      });
      core.setNotice(
        "已生成知识候选 " + String(res.proposal?.id || "").slice(0, 8) + "，可在「进化中心」审批",
      );
    } catch (err) {
      core.setNotice("生成知识候选失败: " + String(err));
    }
  };

  const selectNav = (id: NavPage) => {
    core.nav.set(id);
    if (id === "knowledge") void loadKnowledge();
    if (id === "graph") void engineering.loadGraphSymbols();
    if (id === "fabric") void engineering.loadFabric();
    if (id === "git") void git.loadGitStatus();
    if (id === "skills") void skills.loadSkills();
    if (id === "cost") void observability.loadObservability();
    if (id === "evolution") void engineering.loadEvolution();
    if (id === "lab") void engineering.loadLab();
  };

  const openCostRun = (runId?: string | null) => {
    core.nav.set("cost");
    void observability.loadObservability(runId || undefined);
  };

  const openProject = async () => {
    if (!core.teamRunning()) stashQueue();
    files.resetProjectTree();
    files.closeFileReview();
    engineering.resetGraph();
    git.resetGit();
    review.resetReviews();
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

  const setAgent = (value: string) => {
    core.agent.set(value);
  };
  const openOnboarding = () => {
    core.onboardingOpen.set(true);
  };
  const openActiveTeam = async () => {
    const id = core.teamActiveRunId() || core.activeTeamRun()?.runId || null;
    if (id) await chat.loadRun(id);
  };

  void settings.refreshBootstrap();
  void agents.loadAgents();
  void skills.loadSkills();
  setInterval(() => {
    void pollLive();
  }, 260);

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
    runMeta: core.runMeta, usage: core.usage, contextUsage: core.contextUsage, settingsOpen: core.settingsOpen, dataDir: core.dataDir,
    appVersion: core.appVersion, piDir: core.piDir, legacyPiDir: core.legacyPiDir,
    modelConfigError: core.modelConfigError, attachments: core.attachments, nav: core.nav,
    rightPanelClosed: core.rightPanelClosed, toggleRightPanel: core.toggleRightPanel,
    inspectorTab: core.inspectorTab, inspectorTabChosen: core.inspectorTabChosen,
    projectTree: core.projectTree, projectTreeBusy: core.projectTreeBusy, projectTreeError: core.projectTreeError,
    projectTreeTruncated: core.projectTreeTruncated, treeExpanded: core.treeExpanded,
    reviewPath: core.reviewPath, reviewContent: core.reviewContent, reviewBinary: core.reviewBinary,
    reviewTruncated: core.reviewTruncated, reviewError: core.reviewError, reviewLoading: core.reviewLoading,
    notice: core.notice, setNotice: core.setNotice, taskAlerts: core.taskAlerts, backendOk: core.backendOk,
    knowledgeItems: core.knowledgeItems, experiences: core.experiences, knowledgeBusy: core.knowledgeBusy,
    knowledgeInstructions, knowledgeManifest, memoryPlaybook,
    verifyBusy: core.verifyBusy, verifyResult: core.verifyResult, expandedTools: core.expandedTools,
    pendingDelete: core.pendingDelete, deleteBusy: core.deleteBusy, deleteError: core.deleteError,
    teamGoal: core.teamGoal, teamPlanning: core.teamPlanning, teamPlan: core.teamPlan,
    teamMaxAgents: core.teamMaxAgents, teamVerifyLevel: core.teamVerifyLevel, teamVerifyNodes: core.teamVerifyNodes, teamRun: core.teamRun,
    teamRunId: core.teamRunId, activeTeamRun: core.activeTeamRun, teamActiveRunId: core.teamActiveRunId, teamApprovalPolicy: core.teamApprovalPolicy,
    teamModel: core.teamModel, teamThinkingLevel: core.teamThinkingLevel, teamAttachments: core.teamAttachments,
    // selectors
    teamRunning: core.teamRunning, anyBusy: core.anyBusy, filteredTasks: core.filteredTasks, modelSpec: core.modelSpec,
    // team
    generateTeamPlan: team.generateTeamPlan, usePlanForTeam: team.usePlanForTeam, startTeam: team.startTeam,
    cancelTeam: team.cancelTeam, resetTeamForm: team.resetTeamForm, openActiveTeam,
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
    mcpServers: settings.mcpServers, mcpError: settings.mcpError, loadMcpServers: settings.loadMcpServers,
    // chat
    loadRun: chat.loadRun, send: chat.send, retry: chat.retry, cancel: chat.cancel, newTask: chat.newTask,
    queueFollowUp: chat.queueFollowUp, removeFollowUp: chat.removeFollowUp,
    setApprovalPolicy: chat.setApprovalPolicy, compactContext: chat.compactContext,
    resumeInterrupted: chat.resumeInterrupted,
    forkFromTurn: chat.forkFromTurn,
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
    loadGitStatus: git.loadGitStatus, selectGitFile: git.selectGitFile,
    stageGitPath: git.stageGitPath, commitGit: git.commitGit, resetGit: git.resetGit,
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
    loadObservability: observability.loadObservability,
    exportOpen: exportSlice.exportOpen, exportData: exportSlice.exportData, exportBusy: exportSlice.exportBusy,
    openExport: exportSlice.openExport, setExportFormat: exportSlice.setExportFormat,
    saveExport: exportSlice.saveExport, closeExport: exportSlice.closeExport,
    loadGraphSymbols: engineering.loadGraphSymbols, searchGraphSymbols: engineering.searchGraphSymbols,
    setGraphQuery: engineering.setGraphQuery, selectGraphSymbol: engineering.selectGraphSymbol,
    runGraphImpact: engineering.runGraphImpact, setGraphTab: engineering.setGraphTab,
    setGraphDepth: engineering.setGraphDepth, resetGraph: engineering.resetGraph,
    loadEvolution: engineering.loadEvolution, scanOpportunities: engineering.scanOpportunities,
    autoEvolve: engineering.autoEvolve,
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
    // approvals, navigation, knowledge, verification
    approve, answerQuestion, decidePlan, undoRun, selectNav, openCostRun, loadKnowledge, addKnowledge, runVerify,
    updateKnowledge, deleteKnowledge, toggleKnowledge, setExperienceStatus, knowledgeFromExperience, curateMemory,
  };
}

export type AppState = ReturnType<typeof createAppState>;
