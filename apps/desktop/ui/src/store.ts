import { computed, effect } from "nsh";
import { api } from "./api";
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
import { startTaskSync } from "./state/polling";
import { createProjectSetup } from "./state/project";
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
  const { resetKnowledge, ...knowledge } = createKnowledge(core);
  const { refreshRunLists, ...settings } = createSettings(core, {
    resetProjectState,
    activateProjectOverview: (project, reopen) => void activateProjectOverview(project, reopen),
  });
  const projectSelection = { selectProject: settings.selectProject, refreshRunLists };
  const { resetMission, syncMissionId, ...mission } = createMission(core, projectSelection);
  const { activateProjectOverview, syncProject, watchProject, ...projectSetup } = createProjectSetup(core, projectSelection);
  const { resetChat, newTask, finishRun, finishSaveFailure, viewVersion, ...chat } = createChat(core, {
    clearAttachments,
    ...projectSelection,
  });
  const { pollLive, ...liveActions } = createLiveRuns(core, { finishRun, finishSaveFailure, viewVersion }, files);

  function resetProjectState() {
    resetChat();
    resetMission();
    resetKnowledge();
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
  // Only the visible running conversation needs clock ticks while the bridge waits.
  effect(() => {
    const id = core.currentRun();
    if (!id || !core.busy() || core.nav() !== "chat") return;
    const timer = setInterval(() => {
      if (id !== core.currentRun()) return;
      core.live.update((run) => run?.running && run.startedAt
        ? { ...run, elapsedMs: Math.max(run.elapsedMs, Date.now() - run.startedAt) }
        : run);
    }, 250);
    return () => clearInterval(timer);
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
    ...projectSetup,
    ...liveActions,
    ...mission,
    ...createApprovals(core),
    ...createEvolution(core),
    ...createExport(core),
    ...fabric,
    ...knowledge,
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
