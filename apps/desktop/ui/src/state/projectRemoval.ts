import { signal } from "nsh";
import { api } from "../api";
import type { ProjectRemovalMode } from "../api/generated";
import { t } from "../i18n";
import type { Project } from "../types";
import type { StoreCore } from "./core";

export type { ProjectRemovalMode };

type ProjectRemovalContext = Pick<StoreCore, "project" | "setNotice" | "setProject">;

/** Coordinates the "Remove project" confirmation dialog shared by the project switcher and home card. */
export function createProjectRemoval(
  core: ProjectRemovalContext,
  deps: {
    resetProjectState: () => void;
    refreshBootstrap: () => Promise<void>;
    refreshMissions: () => Promise<void>;
    saveSettings: (patch: { projectId: string }) => Promise<unknown>;
  },
) {
  const pendingRemoveProject = signal<Project | null>(null);
  const removeMode = signal<ProjectRemovalMode>("archive");
  const removeBusy = signal(false);
  const removeError = signal("");

  const requestRemoveProject = (p: Project) => {
    if (removeBusy()) return;
    removeMode.set("archive");
    removeError.set("");
    pendingRemoveProject.set(p);
  };

  const cancelRemoveProject = () => {
    if (removeBusy()) return;
    pendingRemoveProject.set(null);
    removeError.set("");
  };

  const setRemoveMode = (mode: ProjectRemovalMode) => {
    if (!removeBusy()) removeMode.set(mode);
  };

  const confirmRemoveProject = async () => {
    const target = pendingRemoveProject();
    if (!target || removeBusy()) return;
    const mode = removeMode();
    removeBusy.set(true);
    removeError.set("");
    try {
      await api("/project/remove", { projectId: target.id, mode });
      if (core.project()?.id === target.id) {
        core.setProject(null);
        deps.resetProjectState();
        await deps.saveSettings({ projectId: "" });
      }
      await deps.refreshBootstrap();
      await deps.refreshMissions();
      core.setNotice(mode === "archive" ? t("project.removeArchiveDone") : t("project.removeDeleteDone"));
      pendingRemoveProject.set(null);
    } catch (err) {
      removeError.set(err instanceof Error ? err.message : String(err));
    } finally {
      removeBusy.set(false);
    }
  };

  return {
    pendingRemoveProject,
    removeMode,
    removeBusy,
    removeError,
    requestRemoveProject,
    cancelRemoveProject,
    setRemoveMode,
    confirmRemoveProject,
  };
}
