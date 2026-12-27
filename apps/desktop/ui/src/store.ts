import { createAgents } from "./state/agents";
import { createApprovals } from "./state/approvals";
import { createAttachments } from "./state/attachments";
import { createChat } from "./state/chat";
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
import { startTaskPolling } from "./state/polling";
import { createReview } from "./state/review";
import { createSettings } from "./state/settings";
import { createSkills } from "./state/skills";
import { createVerification } from "./state/verification";

export type { NavPage };

/**
 * Composition root: builds the shared reactive core, injects domain slices
 * with explicit dependencies, wires cross-cutting actions, and exposes the
 * public `AppState` contract consumed by TSX components.
 */
export function createAppState() {
  const core = createCore();
  const agents = createAgents(core);
  const { clearAttachments, ...attachments } = createAttachments(core, core.attachments, core.busy);
  const { resetFabric, ...fabric } = createFabric(core);
  const { resetProjectTree, ...files } = createFiles(core);
  const { resetReviews, ...review } = createReview(core);
  const graph = createGraph(core);
  const git = createGit(core);
  const skills = createSkills(core);
  const observability = createObservability(core);
  const { resetMission, ...mission } = createMission(core);
  const { refreshRunLists, ...settings } = createSettings(core, { resetProjectState });
  const { resetChat, newTask, finishRun, finishSaveFailure, viewVersion, ...chat } = createChat(core, {
    clearAttachments,
    requestPoll: () => void pollLive(),
    refreshRunLists,
    selectProject: settings.selectProject,
  });
  const { pollLive, ...liveActions } = createLiveRuns(core, { finishRun, finishSaveFailure }, files);

  function resetProjectState() {
    resetChat();
    resetMission();
    resetFabric();
    resetProjectTree();
    files.closeFileReview();
    graph.resetGraph();
    git.resetGit();
    resetReviews();
  }

  const selectNav = (id: NavPage) => {
    core.nav.set(id);
    if (id === "team") {
      mission.syncSideApprovalPanel();
      void mission.refreshMissions();
      if (core.selectedMissionId()) void mission.refreshActiveMission();
    } else {
      core.approvalDetailOpen.set(false);
      core.approvalDetailItem.set(null);
    }
  };

  const openCostRun = (runId?: string | null) => {
    settings.openSettings("cost");
    void observability.loadObservability(runId || undefined);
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
    newTask();
  };

  return {
    ...core,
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
    ...liveActions,
    ...mission,
    ...createApprovals(core),
    ...createEvolution(core),
    ...createExport(core),
    ...fabric,
    ...createKnowledge(core),
    ...createLab(core),
    ...createMentions(),
    ...createVerification(core, viewVersion),
    setAgent,
    openOnboarding,
    selectNav,
    openCostRun,
    newTask: newTaskOrMission,
  };
}

export type AppState = ReturnType<typeof createAppState>;
