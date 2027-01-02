import { computed, effect } from "nsh";
import { api } from "./api";
import { createAgents } from "./state/agents";
import { createAgentLanes } from "./state/agentLanes";
import { createApprovals } from "./state/approvals";
import { createAttachments } from "./state/attachments";
import { createChat } from "./state/chat";
import { createConversationState } from "./state/conversation";
import { createCore, type NavPage } from "./state/core";
import { createEvolution } from "./state/evolution";
import { createExport } from "./state/export";
import { createFabric } from "./state/fabric";
import { createFiles } from "./state/files";
import { createGit } from "./state/git";
import { createGraph } from "./state/graph";
import { createKnowledge } from "./state/knowledge";
import { createLab } from "./state/lab";
import { createLiveRuns } from "./state/live";
import { createMentions } from "./state/mentions";
import { createMission } from "./state/mission";
import { createObservability } from "./state/observability";
import { createOrgCollab } from "./state/orgCollab";
import { createOrgTeams } from "./state/orgTeams";
import { startTaskSync } from "./state/polling";
import { createProjectSetup } from "./state/project";
import { createReview } from "./state/review";
import { createRoleAdmin } from "./state/roleAdmin";
import { createSettings } from "./state/settings";
import { createSkills } from "./state/skills";
import { createVerification } from "./state/verification";
import { createProjectRemoval } from "./state/projectRemoval";
import { toPublicState } from "./state/publicState";
import { allowsNavPage, normalizeScope } from "./lib/scope";

export type { NavPage };

/**
 * Composition root: builds the shared reactive core, injects domain slices
 * with explicit dependencies, wires cross-cutting actions, and exposes the
 * public `AppState` contract consumed by TSX components.
 */
function buildAppState() {
  const conversation = createConversationState();
  const core = createCore(conversation.view);
  const agents = createAgents(core);
  const { clearAttachments, ...attachments } = createAttachments(core);
  const { resetFabric, ...fabric } = createFabric(core);
  const { resetProjectTree, ...files } = createFiles(core);
  const { resetReviews, ...review } = createReview(core, conversation.commands);
  const graph = createGraph(core);
  const git = createGit(core);
  const skills = createSkills(core);
  const observability = createObservability(core);
  const { resetKnowledge, ...knowledge } = createKnowledge(core);
  const { refreshRunLists, ...settings } = createSettings(core, {
    resetProjectState,
    activateProjectOverview: (project, reopen) => void activateProjectOverview(project, reopen),
  });
  const projectSelection = { selectProject: settings.selectProject, refreshRunLists };
  const { resetMission, syncMissionId, forgetDelegations, openMission, ...mission } = createMission(core, projectSelection);
  const { activateProjectOverview, syncProject, watchProject, resetProjectSetup, ...projectSetup } = createProjectSetup(core, projectSelection);
  const { resetChat, newTask, finishRun, finishSaveFailure, viewVersion, dispatchFollowUps, openAgentConversation, ...chat } = createChat(core, {
    clearAttachments, resetMission, forgetDelegations, openDelegation: mission.openDelegation,
    ...projectSelection,
  }, conversation.commands);
  const agentLanesState = createAgentLanes(core, { openConversation: openAgentConversation });
  const roleAdminState = createRoleAdmin({ loadAgents: agents.loadAgents });
  const orgTeamsState = createOrgTeams(core);
  const { pollLive, ...liveActions } = createLiveRuns(core, { finishRun, finishSaveFailure, viewVersion, ...conversation.commands, openDelegation: mission.openDelegation }, files);

  function resetProjectState() {
    resetProjectSetup();
    resetChat();
    resetKnowledge();
    resetFabric();
    resetProjectTree();
    files.closeFileReview();
    graph.resetGraph();
    git.resetGit();
    resetReviews();
  }

  const selectNav = (id: NavPage) => {
    if (!allowsNavPage(normalizeScope(core.settings().scope), id)) {
      core.navigate("chat");
      return;
    }
    core.navigate(id);
    if (id === "chat" && core.selectedMissionId()) {
      mission.syncSideApprovalPanel();
      void mission.refreshActiveMission();
    } else {
      core.approval.clear();
    }
  };

  const openCostRun = (runId?: string | null) => {
    settings.openSettings("cost");
    void observability.loadObservability(runId || undefined);
  };

  const setAgent = (value: string) => {
    core.setAgent(value);
  };
  const openOnboarding = () => {
    core.setOnboardingOpen(true);
  };

  void settings.refreshBootstrap();
  void mission.refreshMissions();
  void agents.loadAgents();
  void skills.loadSkills();
  effect(() => {
    if (core.project()?.id) void agentLanesState.loadAgentLanes();
  });
  // Only the visible running conversation needs clock ticks while the bridge waits.
  effect(() => {
    const id = core.currentRun();
    if (!id || !core.busy() || core.nav() !== "chat") return;
    const timer = setInterval(() => {
      if (id !== core.currentRun()) return;
      conversation.commands.tick(id, Date.now());
    }, 250);
    return () => clearInterval(timer);
  });

  // A recovered worker can finish after its original Pi session was interrupted.
  // Dispatch the queued reply only for the still-visible owner and settled run.
  effect(() => {
    const detail = core.missionDetail();
    if (!detail?.runId || core.activeDelegation() || core.busy() || detail.runId !== core.currentRun()) return;
    const view = viewVersion();
    void Promise.resolve().then(() => {
      if (view === viewVersion() && core.currentRun() === detail.runId) dispatchFollowUps();
    });
  });

  const watchedMission = computed(syncMissionId);
  const watchedProject = computed(watchProject);
  effect(() => {
    // A different active set starts a fresh baseline, even if its size didn't change.
    const runs = core.activeRuns();
    const missionId = watchedMission();
    const workspace = watchedProject();
    return startTaskSync({
      runs: runs.length > 0,
      mission: !!missionId,
      pollProject: workspace ? syncProject : undefined,
      wait: (request) => api("/sync/wait", request),
      pollRuns: pollLive,
      pollMission: mission.refreshActiveMission,
    });
  });

  const projectRemoval = createProjectRemoval(core, {
    resetProjectState,
    refreshBootstrap: settings.refreshBootstrap,
    refreshMissions: mission.refreshMissions,
    saveSettings: settings.saveSettings,
  });
  const { commands: _coreCommands, approval: _approvalCommands, ...coreView } = core;

  return {
    ...coreView,
    ...agents,
    ...chat,
    ...attachments,
    ...files,
    ...review,
    ...graph,
    ...git,
    ...skills,
    ...observability,
    ...settings,
    ...projectSetup,
    ...projectRemoval,
    ...liveActions,
    ...mission,
    ...agentLanesState,
    ...roleAdminState,
    ...orgTeamsState,
    ...createOrgCollab(),
    ...createApprovals(core),
    ...createEvolution(core),
    ...createExport(core),
    ...fabric,
    ...knowledge,
    ...createLab(core),
    ...createMentions(),
    ...createVerification(core, viewVersion, conversation.commands),
    setAgent,
    openOnboarding,
    selectNav,
    openCostRun,
    newTask,
    openMission: (id: string) => {
      resetChat();
      return openMission(id);
    },
  };
}

/** Public application state exposes reactive readers and owner commands only. */
export function createAppState() {
  return toPublicState(buildAppState());
}

export type AppState = ReturnType<typeof createAppState>;
