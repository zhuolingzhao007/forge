import { signal } from "nsh";
import { t } from "../i18n";
import { api as desktopApi } from "../api";
import type {
  ProjectAnalysis, ProjectOverview, ProjectPrepareRequest, ProjectRulePreview, ProjectRuleTarget,
} from "../api/generated";
import type { Project, VerificationItem } from "../types";
import { verifyRun } from "./verification";
import type { StoreCore } from "./core";
import type { PublicState } from "./publicState";
import type { ProjectSelection } from "./settings";

export type ProjectPanel = "structure" | "commands" | "graph" | "rules";
type Preferences = Omit<ProjectPrepareRequest, "projectId">;
type RulePreview = ProjectRulePreview & { target: ProjectRuleTarget; content: string };

export function createProjectSetup(
  core: Pick<StoreCore, "project" | "modelSpec" | "thinkingLevel">,
  deps: ProjectSelection,
  api = desktopApi,
) {
  const projectOverview = signal<ProjectOverview | null>(null);
  const projectPanel = signal<ProjectPanel | null>(null);
  const projectError = signal("");
  const projectBusy = signal(false);
  const projectAnalysis = signal<ProjectAnalysis | null>(null);
  const envVerifyResult = signal<VerificationItem | null>(null);
  const envVerifyBusy = signal(false);
  const envVerifyError = signal("");
  let envVerifyRequest = 0;
  const runEnvironmentVerify = async (level = "L2") => {
    const project = core.project();
    if (!project || envVerifyBusy()) return;
    const projectId = project.id;
    const req = ++envVerifyRequest;
    envVerifyBusy.set(true);
    envVerifyError.set("");
    try {
      const item = await verifyRun(project, "", level);
      if (req === envVerifyRequest && core.project()?.id === projectId) envVerifyResult.set(item);
    } catch (err) {
      if (req === envVerifyRequest && core.project()?.id === projectId) envVerifyError.set(t("error.verificationFailed") + String(err));
    } finally {
      if (req === envVerifyRequest) envVerifyBusy.set(false);
    }
  };
  const projectDraft = signal("");
  const configDraft = signal("");
  const rulePreview = signal<RulePreview | null>(null);
  const projectFeedback = signal("");
  const projectSaving = signal(false);
  let active: Project | null = null;
  let selection = 0;
  let requestSeq = 0;
  let lastEpoch: string | undefined;
  let needsBaseline = false;
  let configEdited = false;

  function isCurrent(version: number) {
    const selected = core.project();
    return selection === version && selected?.id === active?.id && selected?.root === active?.root;
  }

  async function readOverview(options?: Preferences) {
    if (!active || projectBusy()) return;
    const projectId = active.id;
    const version = selection;
    const request = ++requestSeq;
    if (options) projectBusy.set(true);
    try {
      const data = options
        ? await api("/project/prepare", { projectId, ...options })
        : await api("/project/status", { projectId });
      if (!isCurrent(version) || request !== requestSeq) return;
      if (data.projectId !== projectId || data.root !== active.root) {
        throw new Error(t("error.projectDirChanged"));
      }
      const previous = projectOverview();
      if (!needsBaseline && previous && previous.phase !== "unavailable") {
        if (data.generation < previous.generation) return;
        if (data.generation === previous.generation && data.updatedAt < previous.updatedAt) return;
      }
      needsBaseline = false;
      projectOverview.set(data);
      if (!configEdited) configDraft.set(data.configDraft);
      projectError.set("");
    } catch (err) {
      if (isCurrent(version) && request === requestSeq) projectError.set(String(err));
    } finally {
      if (options && isCurrent(version)) projectBusy.set(false);
    }
  }

  const prepareProject = (options: Preferences) => readOverview(options);

  // Called for bootstrap, the folder chooser and switching to an existing conversation.
  function activateProjectOverview(project: Project, reopen = false) {
    if (active?.id === project.id && active.root === project.root) {
      if (reopen) return prepareProject({ action: "start" });
      return;
    }
    active = project;
    selection += 1;
    lastEpoch = undefined;
    needsBaseline = false;
    projectBusy.set(false);
    projectSaving.set(false);
    projectOverview.set(null);
    envVerifyRequest += 1;
    envVerifyResult.set(null);
    envVerifyError.set("");
    envVerifyBusy.set(false);
    projectPanel.set(null);
    projectAnalysis.set(null);
    projectDraft.set("");
    configDraft.set("");
    configEdited = false;
    rulePreview.set(null);
    projectFeedback.set("");
    projectError.set("");
    return prepareProject({ action: "start" });
  }

  // Deactivates the active project overview so background sync stops polling a removed project.
  function resetProjectSetup() {
    active = null;
    selection += 1;
    requestSeq += 1;
    lastEpoch = undefined;
    needsBaseline = false;
    configEdited = false;
    projectBusy.set(false);
    projectSaving.set(false);
    projectOverview.set(null);
    envVerifyRequest += 1;
    envVerifyResult.set(null);
    envVerifyError.set("");
    envVerifyBusy.set(false);
    projectPanel.set(null);
    projectAnalysis.set(null);
    projectDraft.set("");
    configDraft.set("");
    rulePreview.set(null);
    projectFeedback.set("");
    projectError.set("");
  }

  const watchProject = () => {
    const overview = projectOverview();
    if (overview?.phase === "unavailable") return null;
    return overview?.projectId || (projectError() ? core.project()?.id : null);
  };

  async function syncProject(changed: boolean, epoch?: string) {
    // A new wait loop may coincide with a host restart or a failed first read.
    if (epoch !== undefined) {
      needsBaseline ||= lastEpoch !== undefined && epoch !== lastEpoch;
      lastEpoch = epoch;
    }
    const phase = projectOverview()?.phase;
    if (needsBaseline || !phase) await readOverview({ action: "start" });
    else if (changed || phase === "starting" || phase === "scanning" || projectError()) await readOverview();
  }

  async function rebindProject(replacement = false) {
    if (!active || projectBusy()) return;
    if (replacement && !projectOverview()?.replaced) return;
    const version = selection;
    const projectId = active.id;
    requestSeq += 1;
    projectBusy.set(true);
    try {
      const path = replacement ? active.root : (await api("/pick_project")).path;
      if (!path || !isCurrent(version)) return;
      const project = await api("/project/rebind", { projectId, path, replacement });
      // A replacement changes both the opened project and the old history's binding.
      // Read both records even if the user switched projects during the write.
      await deps.refreshRunLists();
      if (!isCurrent(version)) return;
      if (project.id === active.id && project.root === active.root) {
        projectBusy.set(false);
        await readOverview({ action: "start" });
      } else {
        deps.selectProject(project);
      }
    } catch (err) {
      if (isCurrent(version)) projectError.set(t("error.relocateFailed") + String(err));
    } finally {
      if (isCurrent(version)) projectBusy.set(false);
    }
  }

  function openProjectPanel(panel: ProjectPanel) {
    projectPanel.set(panel);
    if (panel === "commands" && projectOverview()?.phase !== "unavailable") void prepareProject({ action: "check" });
    else if (projectOverview()) void readOverview();
  }

  const editProjectDraft = (target: ProjectRuleTarget, content: string) => {
    if (target === "AGENTS.md") projectDraft.set(content);
    else {
      configEdited = true;
      configDraft.set(content);
    }
    rulePreview.set(null);
    projectFeedback.set("");
  };

  // Explicit user actions only. Never start a model or write a file on activation.
  async function runProjectAction(action: (projectId: string, version: number) => Promise<void>) {
    if (!active || projectSaving() || projectOverview()?.phase === "unavailable") return;
    const version = selection;
    projectSaving.set(true);
    projectFeedback.set("");
    try {
      await action(active.id, version);
    } catch (err) {
      if (isCurrent(version)) projectFeedback.set(t("error.operationFailedTitle") + String(err));
    } finally {
      if (isCurrent(version)) projectSaving.set(false);
    }
  }

  const analyzeProject = () => runProjectAction(async (projectId, version) => {
    const before = projectDraft();
    const analysis = await api("/project/analyze", { projectId, model: core.modelSpec(), thinkingLevel: core.thinkingLevel() });
    if (!isCurrent(version) || analysis.projectId !== projectId) return;
    if (analysis.revision !== projectOverview()?.revision || before !== projectDraft()) {
      projectFeedback.set(t("error.graphOrDraftChanged"));
      return;
    }
    projectAnalysis.set(analysis);
    editProjectDraft("AGENTS.md", analysis.content);
    if (projectPanel() === "structure") projectPanel.set("rules");
  });

  const saveProjectKnowledge = (title: string) => runProjectAction(async (projectId, version) => {
    if (!title.trim() || !projectDraft().trim()) return;
    const result = await api("/knowledge_add", {
      project_id: projectId, kind: "note", title: title.trim(), content: projectDraft().trim(),
    });
    if (isCurrent(version)) projectFeedback.set(result.item.projectId === projectId ? t("knowledge.savedToProjectKnowledge") : t("error.saveFailedRetry"));
  });

  const previewProjectRule = (target: ProjectRuleTarget) => runProjectAction(async (projectId, version) => {
    const draft = target === "AGENTS.md" ? projectDraft : configDraft;
    const content = draft();
    if (!content.trim()) return;
    rulePreview.set(null);
    const preview = await api("/project/rules/preview", { projectId, target, content });
    if (!isCurrent(version) || content !== draft()) return;
    if (!preview.diff) projectFeedback.set(t("status.identicalContent"));
    else rulePreview.set({ ...preview, target, content });
  });

  const applyProjectRule = () => runProjectAction(async (projectId, version) => {
    const preview = rulePreview();
    if (!preview) return;
    const { content, expectedHash, target } = preview;
    rulePreview.set(null);
    if (content !== (target === "AGENTS.md" ? projectDraft() : configDraft())) return;
    const result = await api("/project/rules/apply", { projectId, target, content, expectedHash });
    if (!isCurrent(version)) return;
    if (!result.ok) throw new Error(t("git.previewAgainHint"));
    if (target === ".agent/project.toml" && configDraft() === content) configEdited = false;
    projectFeedback.set(t("common.wrotePrefix") + target);
    await prepareProject({ action: "check" });
  });

  const closeProjectPanel = () => {
    projectPanel.set(null);
  };

  const clearRulePreview = () => {
    rulePreview.set(null);
  };

  return {
    projectOverview, projectPanel, projectBusy, projectError, projectAnalysis, projectDraft, configDraft,
    envVerifyResult, envVerifyBusy, envVerifyError, runEnvironmentVerify,
    projectFeedback, projectSaving, rulePreview, activateProjectOverview, prepareProject, openProjectPanel,
    closeProjectPanel, clearRulePreview,
    rebindProject, syncProject, watchProject, analyzeProject, saveProjectKnowledge, editProjectDraft,
    previewProjectRule, applyProjectRule,
    resetProjectSetup,
  };
}

export type ProjectSetup = PublicState<
  Omit<ReturnType<typeof createProjectSetup>, "activateProjectOverview" | "syncProject" | "watchProject" | "resetProjectSetup">
>;
