import { colorScheme, setColorScheme } from "nsh";
import { api } from "../api";
import type { LiveRun, Project, UiSettings } from "../types";
import { DEFAULT_SETTINGS, type StoreCore } from "./core";

export type SettingsPatch = {
  model?: string;
  approvalPolicy?: string;
  theme?: string;
  projectId?: string;
  teamMaxAgents?: number;
  teamVerifyLevel?: string;
};

/** Bootstrap, persisted preferences, model catalogue and project switching. */
export function createSettings(core: StoreCore, deps: { clearAttachments: () => void }) {
  const {
    projects, runs, models, providers, settings, project, model, dataDir, appVersion, piDir, backendOk,
    teamMaxAgents, teamVerifyLevel, live, currentRun, setNotice, anyBusy, resetThread, resetTeam,
  } = core;

  let bootstrapped = false;

  const refreshBootstrap = async () => {
    try {
      const data = await api("/bootstrap");
      const nextProjects: Project[] = data.projects || [];
      projects.set(nextProjects);
      runs.set(data.runs || []);
      models.set(data.models || []);
      providers.set(data.providers || []);
      dataDir.set(data.dataDir || "");
      appVersion.set(data.appVersion || "");
      piDir.set(data.piDir || "");
      backendOk.set(true);
      const nextSettings: UiSettings = { ...DEFAULT_SETTINGS, ...(data.settings || {}) };
      settings.set(nextSettings);
      if (!bootstrapped) {
        bootstrapped = true;
        model.set(nextSettings.model || "auto");
        teamMaxAgents.set(String(nextSettings.teamMaxAgents || 2));
        teamVerifyLevel.set(nextSettings.teamVerifyLevel || "none");
        if (nextSettings.theme === "light" || nextSettings.theme === "dark") {
          setColorScheme(nextSettings.theme);
        }
        const saved = nextProjects.find((p) => p.id === nextSettings.projectId);
        if (saved) {
          project.set(saved);
        } else if (nextProjects.length > 0) {
          project.set(nextProjects[0]);
        }
      } else {
        const cur = project();
        const fresh = cur ? nextProjects.find((p) => p.id === cur.id) : undefined;
        if (fresh) project.set(fresh);
      }
      const liveMap = data.live || {};
      const rid = currentRun();
      if (rid && liveMap[rid]) {
        live.set(liveMap[rid] as LiveRun);
      }
    } catch (err) {
      backendOk.set(false);
      setNotice("连接后端失败: " + String(err));
    }
  };

  const saveSettings = async (patch: SettingsPatch) => {
    try {
      const data = await api("/settings", patch);
      if (data.settings) {
        const next: UiSettings = { ...DEFAULT_SETTINGS, ...data.settings };
        settings.set(next);
        if (patch.model !== undefined) model.set(next.model || "auto");
        if (patch.teamMaxAgents !== undefined) teamMaxAgents.set(String(next.teamMaxAgents || 2));
        if (patch.teamVerifyLevel !== undefined) teamVerifyLevel.set(next.teamVerifyLevel || "none");
        if (patch.theme === "light" || patch.theme === "dark") setColorScheme(patch.theme);
      }
    } catch (err) {
      setNotice("保存设置失败: " + String(err));
    }
  };

  const openPath = async (path: string): Promise<string | null> => {
    if (!path) return "路径为空";
    try {
      await api("/open_path", { path });
      return null;
    } catch (err) {
      return String(err);
    }
  };

  const refreshModels = async () => {
    await refreshBootstrap();
    setNotice(`已重新读取模型列表（${models().length} 个）`);
  };

  const setModel = (value: string) => {
    model.set(value);
    settings.update((s) => ({ ...s, model: value }));
    void saveSettings({ model: value });
  };

  const selectProject = (p: Project) => {
    if (anyBusy()) return;
    project.set(p);
    resetThread();
    resetTeam();
    deps.clearAttachments();
    void saveSettings({ projectId: p.id });
    setNotice("");
  };

  const openProject = async () => {
    if (anyBusy()) return;
    try {
      const picked = await api("/pick_project");
      if (!picked.path) return;
      const p = (await api("/open_project", { path: picked.path })) as Project;
      project.set(p);
      resetThread();
      resetTeam();
      deps.clearAttachments();
      await refreshBootstrap();
      setNotice(`已打开项目 ${p.name}`);
    } catch (err) {
      setNotice("打开项目失败: " + String(err));
    }
  };

  /** Lightweight refresh of run/project lists after a run finishes. */
  const refreshRunLists = async () => {
    try {
      const data = await api("/bootstrap");
      if (data.runs) runs.set(data.runs);
      if (data.projects) projects.set(data.projects);
    } catch {
      // the run itself is finished; a stale list refreshes on the next action
    }
  };

  const toggleTheme = () => {
    const next = colorScheme() === "dark" ? "light" : "dark";
    setColorScheme(next);
    void saveSettings({ theme: next });
  };

  return { refreshBootstrap, refreshRunLists, saveSettings, setModel, selectProject, openProject, openPath, refreshModels, toggleTheme };
}
