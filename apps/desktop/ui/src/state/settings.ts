import { colorScheme, setColorScheme, signal } from "nsh";
import { api } from "../api";
import type { LiveRun, McpServerInfo, Project, ProviderActionResult, ProviderInput, UiSettings } from "../types";
import { DEFAULT_SETTINGS, type StoreCore } from "./core";

export type SettingsPatch = {
  model?: string;
  theme?: string;
  projectId?: string;
  teamMaxAgents?: number;
  teamVerifyLevel?: string;
  teamVerifyNodes?: string;
  contextMode?: boolean;
  showShortcutHints?: boolean;
  thinkingLevel?: string;
  sandboxTier?: string;
  onboardingDone?: boolean;
};

/** Bootstrap, persisted preferences, model catalogue and project switching. */
export function createSettings(core: StoreCore, deps: { clearAttachments: () => void; clearTeamAttachments: () => void }) {
  const {
    projects, runs, models, providers, settings, project, model, thinkingLevel, dataDir, appVersion, piDir, legacyPiDir,
    modelConfigError, backendOk, teamMaxAgents, teamVerifyLevel, teamVerifyNodes, live, activeRuns, liveRuns, currentRun, turns, threadId, busy,
    teamModel, teamThinkingLevel, teamGoal, teamPlan, teamPlanning, onboardingOpen,
    setNotice, resetThread, resetTeam,
  } = core;
  const mcpServers = signal<McpServerInfo[]>([]);
  const mcpError = signal("");

  const loadMcpServers = async (): Promise<void> => {
    try {
      const p = project();
      const res = await api("/mcp/servers", p ? { workspace: p.root } : {});
      mcpServers.set((res.servers || []) as McpServerInfo[]);
      mcpError.set("");
    } catch (err) {
      mcpServers.set([]);
      mcpError.set(String(err));
    }
  };

  const applyCatalog = (data: any) => {
    if (Array.isArray(data.models)) models.set(data.models);
    if (Array.isArray(data.providers)) providers.set(data.providers);
    if (data.modelConfigError !== undefined) modelConfigError.set(data.modelConfigError || null);
    if (typeof data.piDir === "string" && data.piDir !== "") piDir.set(data.piDir);
    if (typeof data.legacyPiDir === "string") legacyPiDir.set(data.legacyPiDir);
  };

  let bootstrapped = false;
  let settingsQueue: Promise<unknown> = Promise.resolve();
  const writeSettings = (payload: Record<string, unknown>): Promise<any> => {
    const next = settingsQueue.then(
      () => api("/settings", payload),
      () => api("/settings", payload),
    );
    settingsQueue = next.catch(() => undefined);
    return next;
  };

  const refreshBootstrap = async () => {
    try {
      const data = await api("/bootstrap");
      const nextProjects: Project[] = data.projects || [];
      projects.set(nextProjects);
      runs.set(data.runs || []);
      applyCatalog(data);
      dataDir.set(data.dataDir || "");
      appVersion.set(data.appVersion || "");
      backendOk.set(true);
      const nextSettings: UiSettings = { ...DEFAULT_SETTINGS, ...(data.settings || {}) };
      settings.set(nextSettings);
      if (!bootstrapped) {
        bootstrapped = true;
        model.set(nextSettings.model || "auto");
        thinkingLevel.set(nextSettings.thinkingLevel || "medium");
        teamModel.set(nextSettings.model || "auto");
        teamThinkingLevel.set(nextSettings.thinkingLevel || "medium");
        teamMaxAgents.set(String(nextSettings.teamMaxAgents || 2));
        teamVerifyLevel.set(nextSettings.teamVerifyLevel || "none");
        teamVerifyNodes.set(nextSettings.teamVerifyNodes || "none");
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
      const liveMap = (data.live || {}) as Record<string, LiveRun>;
      liveRuns.set(liveMap);
      const runningIds = Object.keys(liveMap).filter((id) => liveMap[id] && liveMap[id].running);
      if (runningIds.length > 0) {
        activeRuns.update((list) => Array.from(new Set([...list, ...runningIds])));
      }
      const rid = currentRun();
      if (rid && liveMap[rid]) {
        live.set(liveMap[rid]);
        if (liveMap[rid].running) busy.set(true);
      }
    } catch (err) {
      backendOk.set(false);
      setNotice("连接后端失败: " + String(err));
    }
  };

  const saveSettings = async (patch: SettingsPatch) => {
    try {
      const data = await writeSettings(patch);
      applyCatalog(data);
      if (data.settings) {
        const next: UiSettings = { ...DEFAULT_SETTINGS, ...data.settings };
        settings.set(next);
        const freshConversation = turns().length === 0 && !threadId() && !busy();
        const freshTeamForm = teamGoal().trim() === "" && teamPlan() === null && !teamPlanning();
        if (patch.model !== undefined && freshConversation) model.set(next.model || "auto");
        if (patch.thinkingLevel !== undefined && freshConversation) thinkingLevel.set(next.thinkingLevel || "medium");
        if (patch.model !== undefined && freshTeamForm) teamModel.set(next.model || "auto");
        if (patch.thinkingLevel !== undefined && freshTeamForm) teamThinkingLevel.set(next.thinkingLevel || "medium");
        if (patch.teamMaxAgents !== undefined) teamMaxAgents.set(String(next.teamMaxAgents || 2));
        if (patch.teamVerifyLevel !== undefined) teamVerifyLevel.set(next.teamVerifyLevel || "none");
        if (patch.teamVerifyNodes !== undefined) teamVerifyNodes.set(next.teamVerifyNodes || "none");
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

  /** Opens a workspace-relative changed file in its default editor; reports failures as a notice. */
  const openProjectFile = async (relPath: string): Promise<void> => {
    const root = project() ? project()!.root : "";
    if (!root || !relPath) return;
    const err = await openPath(root.replace(/\/+$/, "") + "/" + relPath.replace(/^\/+/, ""));
    if (err) setNotice("打开文件失败: " + err);
  };

  const saveProvider = async (input: ProviderInput): Promise<ProviderActionResult> => {
    try {
      const data = await writeSettings({
        provider: {
          id: input.id,
          name: input.name,
          baseUrl: input.baseUrl,
          api: input.api,
          apiKey: input.apiKey,
          clearApiKey: input.clearApiKey,
          models: input.models,
        },
      });
      applyCatalog(data);
      setNotice(`已保存 Provider ${input.id}`);
      return { ok: true, message: `已保存 Provider ${input.id}` };
    } catch (err) {
      return { ok: false, error: String(err) };
    }
  };

  const deleteProvider = async (id: string): Promise<ProviderActionResult> => {
    try {
      const data = await writeSettings({ deleteProvider: id });
      applyCatalog(data);
      setNotice(`已删除 Provider ${id}`);
      return { ok: true, message: `已删除 Provider ${id}` };
    } catch (err) {
      return { ok: false, error: String(err) };
    }
  };

  const importLegacyProviders = async (): Promise<ProviderActionResult> => {
    try {
      const data = await api("/providers/import", { merge: true });
      applyCatalog(data);
      const imported = Number(data.imported || 0);
      const skipped = Number(data.skipped || 0);
      const message = skipped > 0
        ? `已导入 ${imported} 个 Provider，跳过已存在的 ${skipped} 个`
        : `已导入 ${imported} 个 Provider`;
      setNotice(message);
      return { ok: true, message, imported, skipped };
    } catch (err) {
      return { ok: false, error: String(err) };
    }
  };

  const refreshModels = async () => {
    await refreshBootstrap();
    setNotice(`已重新读取模型列表（${models().length} 个）`);
  };

  const setThinkingLevel = (value: string) => {
    thinkingLevel.set(value);
  };

  const setModel = (value: string) => {
    model.set(value);
  };

  const selectProject = (p: Project) => {
    if (project()?.id === p.id) return;
    project.set(p);
    resetThread();
    resetTeam();
    deps.clearAttachments();
    deps.clearTeamAttachments();
    void saveSettings({ projectId: p.id });
    setNotice("");
  };

  const openProject = async () => {
    try {
      const picked = await api("/pick_project");
      if (!picked.path) return;
      const p = (await api("/open_project", { path: picked.path })) as Project;
      project.set(p);
      resetThread();
      resetTeam();
      deps.clearAttachments();
      deps.clearTeamAttachments();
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

  const completeOnboarding = async () => {
    onboardingOpen.set(false);
    await saveSettings({ onboardingDone: true });
  };

  return {
    refreshBootstrap, refreshRunLists, saveSettings, setModel, setThinkingLevel, selectProject, openProject, openPath, openProjectFile,
    refreshModels, saveProvider, deleteProvider, importLegacyProviders, toggleTheme,
    mcpServers, mcpError, loadMcpServers, completeOnboarding,
  };
}
