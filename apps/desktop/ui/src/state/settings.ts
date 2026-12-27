import { colorScheme, setColorScheme, setTheme, signal } from "nsh";
import { api } from "../api";
import type {
  ApprovalOverview,
  ContextIndexStats,
  LiveRun,
  McpServerInfo,
  Project,
  ProviderActionResult,
  ProviderInput,
  SystemInfo,
  UiSettings,
} from "../types";
import { buildThemedAppTheme, codeThemeById, DEFAULT_CODE_THEME_ID } from "../lib/codeThemes";
import type { McpScope, SettingsSectionId } from "../lib/settings";
import { DEFAULT_SETTINGS, type StoreCore } from "./core";
import themeJson from "../../theme.json";

export type SettingsPatch = {
  model?: string;
  theme?: string;
  codeTheme?: string;
  projectId?: string;
  contextMode?: boolean;
  showShortcutHints?: boolean;
  thinkingLevel?: string;
  sandboxTier?: string;
  defaultApprovalPolicy?: string;
  defaultMaxAgents?: number;
  missionConfirmMode?: string;
  onboardingDone?: boolean;
  autoEvolve?: boolean;
};

export type McpSaveInput = {
  name: string;
  scope: McpScope;
  command: string;
  args: string[];
  env?: Record<string, string>;
  preserveEnv?: boolean;
  enabled: boolean;
};

export type SettingsActionResult = { ok: boolean; error?: string };

function isMissionConfirmMode(v: string): v is "auto" | "key" | "strict" {
  return v === "auto" || v === "key" || v === "strict";
}

function applyThemeScheme(theme: string | null | undefined): void {
  if (theme === "light" || theme === "dark" || theme === "system") setColorScheme(theme);
}

/** Applies a code theme preset on top of theme.json's tokens; "default" restores NSH's built-in palette. */
function applyCodeTheme(id: string | null | undefined): void {
  const preset = codeThemeById(id);
  if (preset.id === DEFAULT_CODE_THEME_ID) {
    setTheme(null);
    return;
  }
  try {
    setTheme(buildThemedAppTheme(themeJson, preset) as any);
  } catch {
    setTheme(null);
  }
}

function stringList(v: unknown): string[] {
  return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
}

function normalizeMcpServers(raw: unknown): McpServerInfo[] {
  if (!Array.isArray(raw)) return [];
  const out: McpServerInfo[] = [];
  for (const item of raw) {
    if (typeof item !== "object" || item === null || !("name" in item) || typeof item.name !== "string" || !item.name) continue;
    const command = "command" in item && typeof item.command === "string" ? item.command : "";
    const args = "args" in item ? stringList(item.args) : [];
    const envKeys = "envKeys" in item ? stringList(item.envKeys) : [];
    const source = "source" in item && item.source === "project" ? "project" : "global";
    const file = "file" in item && typeof item.file === "string" ? item.file : "";
    out.push({
      name: item.name,
      command,
      args,
      envKeys,
      enabled: !("enabled" in item) || item.enabled !== false,
      source,
      file,
    });
  }
  return out;
}

function normalizeApprovalOverview(raw: unknown): ApprovalOverview {
  const list = typeof raw === "object" && raw !== null && "threads" in raw && Array.isArray(raw.threads) ? raw.threads : [];
  const threads = [];
  for (const item of list) {
    if (typeof item !== "object" || item === null || !("threadId" in item) || typeof item.threadId !== "string" || !item.threadId) continue;
    const commandPrefixes = "commandPrefixes" in item ? stringList(item.commandPrefixes) : [];
    const actions = "actions" in item ? stringList(item.actions) : [];
    const count = commandPrefixes.length + actions.length;
    if (count === 0) continue;
    threads.push({
      threadId: item.threadId,
      title: "title" in item && typeof item.title === "string" && item.title ? item.title : item.threadId,
      project: "project" in item && typeof item.project === "string" ? item.project : "",
      commandPrefixes,
      actions,
      count,
    });
  }
  return { threads, totalRules: threads.reduce((sum, t) => sum + t.count, 0) };
}

function normalizeContextStats(raw: unknown): ContextIndexStats | null {
  if (typeof raw !== "object" || raw === null) return null;
  return {
    hasProject: "hasProject" in raw && raw.hasProject === true,
    projectName: "projectName" in raw && typeof raw.projectName === "string" ? raw.projectName : null,
    root: "root" in raw && typeof raw.root === "string" ? raw.root : null,
    sourceCount: "sourceCount" in raw && typeof raw.sourceCount === "number" ? raw.sourceCount : 0,
    chunkCount: "chunkCount" in raw && typeof raw.chunkCount === "number" ? raw.chunkCount : 0,
    indexedBytes: "indexedBytes" in raw && typeof raw.indexedBytes === "number" ? raw.indexedBytes : 0,
    returnedBytes: "returnedBytes" in raw && typeof raw.returnedBytes === "number" ? raw.returnedBytes : 0,
    purgedSources: "purgedSources" in raw && typeof raw.purgedSources === "number" ? raw.purgedSources : 0,
  };
}

/** Bootstrap, persisted preferences, model catalogue and project switching. */
export function createSettings(core: StoreCore, deps: { resetProjectState: () => void }) {
  const {
    projects, runs, models, providers, settings, project, model, thinkingLevel, dataDir, appVersion, piDir, legacyPiDir,
    modelConfigError, backendOk, activeRuns, liveRuns, turns, threadId, busy,
    onboardingOpen, setNotice, missionConfirmMode, approvalPolicy,
  } = core;
  const mcpServers = signal<McpServerInfo[]>([]);
  const mcpError = signal("");
  const mcpBusy = signal(false);

  const settingsSaving = signal(false);
  const settingsSaveError = signal("");

  const approvalOverview = signal<ApprovalOverview>({ threads: [], totalRules: 0 });
  const approvalOverviewBusy = signal(false);
  const approvalOverviewError = signal("");

  const contextIndexStats = signal<ContextIndexStats | null>(null);
  const contextIndexBusy = signal(false);
  const contextIndexError = signal("");

  const systemInfo = signal<SystemInfo | null>(null);
  const systemInfoBusy = signal(false);
  const systemInfoError = signal("");

  const loadMcpServers = async (): Promise<void> => {
    mcpBusy.set(true);
    try {
      const p = project();
      const res = await api("/mcp/servers", p ? { workspace: p.root } : {});
      mcpServers.set(normalizeMcpServers(res.servers));
      mcpError.set("");
    } catch (err) {
      mcpServers.set([]);
      mcpError.set(String(err));
    } finally {
      mcpBusy.set(false);
    }
  };

  const applyCatalogData = (data: { models?: unknown; providers?: unknown; modelConfigError?: unknown; piDir?: unknown; legacyPiDir?: unknown }) => {
    if (Array.isArray(data.models)) models.set(data.models);
    if (Array.isArray(data.providers)) providers.set(data.providers);
    if (data.modelConfigError !== undefined) modelConfigError.set(typeof data.modelConfigError === "string" ? data.modelConfigError : null);
    if (typeof data.piDir === "string" && data.piDir !== "") piDir.set(data.piDir);
    if (typeof data.legacyPiDir === "string") legacyPiDir.set(data.legacyPiDir);
  };

  let bootstrapped = false;
  let bootstrapSeq = 0;
  let listSeq = 0;
  let settingsQueue: Promise<unknown> = Promise.resolve();
  const writeSettings = (payload: Record<string, unknown>) => {
    const next = settingsQueue.then(
      () => api("/settings", payload),
      () => api("/settings", payload),
    );
    settingsQueue = next.catch(() => undefined);
    return next;
  };

  const refreshBootstrap = async () => {
    const request = ++bootstrapSeq;
    const lists = ++listSeq;
    const savedAt = saveSeq;
    try {
      const data = await api("/bootstrap");
      if (request !== bootstrapSeq) return;
      if (lists === listSeq) {
        projects.set(data.projects || []);
        runs.set(data.runs || []);
      }
      const nextProjects = projects();
      applyCatalogData(data);
      dataDir.set(data.dataDir || "");
      appVersion.set(data.appVersion || "");
      backendOk.set(true);
      if (savedAt === saveSeq && !inFlightCount) {
        settings.set({ ...DEFAULT_SETTINGS, ...(data.settings || {}) });
      }
      if (!bootstrapped) {
        bootstrapped = true;
        const nextSettings = settings();
        model.set(nextSettings.model || "auto");
        thinkingLevel.set(nextSettings.thinkingLevel || "medium");
        approvalPolicy.set(nextSettings.defaultApprovalPolicy || "allow");
        if (isMissionConfirmMode(nextSettings.missionConfirmMode)) missionConfirmMode.set(nextSettings.missionConfirmMode);
        applyThemeScheme(nextSettings.theme);
        applyCodeTheme(nextSettings.codeTheme);
        const saved = nextProjects.find((p) => p.id === nextSettings.projectId);
        if (!project() && nextProjects.length) project.set(saved || nextProjects[0]);
        const initial = (data.live || {}) as Record<string, LiveRun>;
        const runningIds = Object.keys(initial).filter((id) => initial[id]?.running);
        if (runningIds.length) {
          liveRuns.update((current) => ({ ...initial, ...current }));
          activeRuns.update((ids) => Array.from(new Set([...ids, ...runningIds])));
        }
      } else {
        const cur = project();
        const fresh = cur ? nextProjects.find((p) => p.id === cur.id) : undefined;
        if (fresh) project.set(fresh);
      }
    } catch (err) {
      if (request !== bootstrapSeq) return;
      backendOk.set(false);
      setNotice("连接后端失败: " + String(err));
    }
  };

  // Optimistic immediate persistence: serializes writes, ignores stale responses, rolls back on failure.
  let saveSeq = 0;
  let inFlightCount = 0;

  const applySideEffects = (patch: SettingsPatch) => {
    if (patch.theme !== undefined) applyThemeScheme(patch.theme);
    if (patch.codeTheme !== undefined) applyCodeTheme(patch.codeTheme);
    if (patch.missionConfirmMode && isMissionConfirmMode(patch.missionConfirmMode)) {
      missionConfirmMode.set(patch.missionConfirmMode);
    }
    const freshConversation = turns().length === 0 && !threadId() && !busy();
    if (freshConversation) {
      if (patch.defaultApprovalPolicy && (patch.defaultApprovalPolicy === "allow" || patch.defaultApprovalPolicy === "ask" || patch.defaultApprovalPolicy === "readonly")) {
        approvalPolicy.set(patch.defaultApprovalPolicy);
      }
      if (patch.model !== undefined) model.set(patch.model || "auto");
      if (patch.thinkingLevel !== undefined) thinkingLevel.set(patch.thinkingLevel || "medium");
    }
  };

  const saveSettings = async (patch: SettingsPatch): Promise<boolean> => {
    const seq = ++saveSeq;
    const prevSettings = settings();
    const prevApproval = approvalPolicy();
    const prevModel = model();
    const prevThinking = thinkingLevel();
    settings.set({ ...prevSettings, ...patch });
    applySideEffects(patch);

    inFlightCount += 1;
    settingsSaving.set(true);
    settingsSaveError.set("");
    try {
      const data: { settings?: Partial<UiSettings>; models?: unknown; providers?: unknown; modelConfigError?: unknown; piDir?: unknown; legacyPiDir?: unknown } = await writeSettings(patch);
      applyCatalogData(data);
      if (seq === saveSeq && data.settings && typeof data.settings === "object") {
        const next: UiSettings = { ...DEFAULT_SETTINGS, ...data.settings };
        settings.set(next);
        if (next.theme === "light" || next.theme === "dark" || next.theme === "system") applyThemeScheme(next.theme);
        applyCodeTheme(next.codeTheme);
        if (isMissionConfirmMode(next.missionConfirmMode)) missionConfirmMode.set(next.missionConfirmMode);
      }
      return true;
    } catch (err) {
      if (seq === saveSeq) {
        settings.set(prevSettings);
        applyThemeScheme(prevSettings.theme);
        applyCodeTheme(prevSettings.codeTheme);
        if (isMissionConfirmMode(prevSettings.missionConfirmMode)) missionConfirmMode.set(prevSettings.missionConfirmMode);
        approvalPolicy.set(prevApproval);
        model.set(prevModel);
        thinkingLevel.set(prevThinking);
        settingsSaveError.set(String(err));
      }
      return false;
    } finally {
      inFlightCount -= 1;
      if (inFlightCount <= 0) {
        inFlightCount = 0;
        settingsSaving.set(false);
      }
    }
  };

  const openSettings = (section?: SettingsSectionId) => {
    if (section) core.settingsSection.set(section);
    settingsSaveError.set("");
    core.settingsOpen.set(true);
  };

  const clearSettingsSaveError = () => {
    settingsSaveError.set("");
  };

  const mcpScopeWorkspace = (scope: McpScope): { workspace?: string } => {
    const p = project();
    return scope === "project" && p ? { workspace: p.root } : {};
  };

  const saveMcpServer = async (input: McpSaveInput): Promise<SettingsActionResult> => {
    try {
      const body: Record<string, unknown> = {
        name: input.name.trim(),
        scope: input.scope,
        command: input.command.trim(),
        args: input.args,
        enabled: input.enabled,
        ...mcpScopeWorkspace(input.scope),
      };
      if (input.preserveEnv) {
        body.preserveEnv = true;
      } else if (input.env) {
        body.env = input.env;
      }
      await api("/mcp/save", body);
      await loadMcpServers();
      return { ok: true };
    } catch (err) {
      return { ok: false, error: String(err) };
    }
  };

  const deleteMcpServer = async (input: { name: string; scope: McpScope }): Promise<SettingsActionResult> => {
    try {
      await api("/mcp/delete", { name: input.name, scope: input.scope, ...mcpScopeWorkspace(input.scope) });
      await loadMcpServers();
      return { ok: true };
    } catch (err) {
      mcpError.set(String(err));
      return { ok: false, error: String(err) };
    }
  };

  const toggleMcpServer = async (server: McpServerInfo, enabled: boolean): Promise<boolean> => {
    const prev = mcpServers();
    const scope: McpScope = server.source === "project" ? "project" : "global";
    mcpServers.update((list) => list.map((m) => (m.name === server.name ? { ...m, enabled } : m)));
    try {
      await api("/mcp/toggle", { name: server.name, scope, enabled, ...mcpScopeWorkspace(scope) });
      await loadMcpServers();
      return true;
    } catch (err) {
      mcpServers.set(prev);
      mcpError.set(String(err));
      return false;
    }
  };

  const testMcpServer = async (server: McpServerInfo): Promise<{ ok: boolean; tools: string[]; error?: string }> => {
    const scope: McpScope = server.source === "project" ? "project" : "global";
    try {
      const res = await api("/mcp/test", { name: server.name, scope, ...mcpScopeWorkspace(scope) });
      const tools = Array.isArray(res.tools) ? res.tools.filter((t: unknown): t is string => typeof t === "string") : [];
      return { ok: true, tools };
    } catch (err) {
      return { ok: false, tools: [], error: String(err) };
    }
  };

  const testMcpDraft = async (input: {
    command: string;
    args: string[];
    env?: Record<string, string>;
    useSavedEnvFor?: string;
    scope: McpScope;
  }): Promise<{ ok: boolean; tools: string[]; error?: string }> => {
    try {
      const body: Record<string, unknown> = {
        command: input.command.trim(),
        args: input.args,
        scope: input.scope,
        ...mcpScopeWorkspace(input.scope),
      };
      if (input.env !== undefined) body.env = input.env;
      if (input.useSavedEnvFor) body.useSavedEnvFor = input.useSavedEnvFor;
      const res = await api("/mcp/test", body);
      if (res.ok === false) {
        return { ok: false, tools: [], error: typeof res.error === "string" ? res.error : "连接失败" };
      }
      const tools = Array.isArray(res.tools) ? res.tools.filter((t: unknown): t is string => typeof t === "string") : [];
      return { ok: true, tools };
    } catch (err) {
      return { ok: false, tools: [], error: String(err) };
    }
  };

  const importMcpServers = async (input: {
    scope: McpScope;
    config: Record<string, unknown>;
    overwrite: boolean;
  }): Promise<{ ok: boolean; imported?: string[]; skipped?: string[]; error?: string }> => {
    try {
      const res = await api("/mcp/import", {
        scope: input.scope,
        config: input.config,
        overwrite: input.overwrite,
        ...mcpScopeWorkspace(input.scope),
      });
      await loadMcpServers();
      const listOfStrings = (v: unknown) =>
        Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
      return { ok: true, imported: listOfStrings(res.imported), skipped: listOfStrings(res.skipped) };
    } catch (err) {
      return { ok: false, error: String(err) };
    }
  };

  const loadApprovalOverview = async (): Promise<void> => {
    try {
      const res = await api("/approvals/overview", {});
      approvalOverview.set(normalizeApprovalOverview(res));
      approvalOverviewError.set("");
    } catch (err) {
      approvalOverviewError.set(String(err));
    }
  };

  const mutateApprovalOverview = async (body: Record<string, unknown>): Promise<boolean> => {
    if (approvalOverviewBusy()) return false;
    approvalOverviewBusy.set(true);
    try {
      const res = await api("/approvals/overview", body);
      approvalOverview.set(normalizeApprovalOverview(res));
      approvalOverviewError.set("");
      return true;
    } catch (err) {
      approvalOverviewError.set(String(err));
      return false;
    } finally {
      approvalOverviewBusy.set(false);
    }
  };

  const loadContextIndexStats = async (): Promise<void> => {
    try {
      const p = project();
      const res = await api("/context/index-stats", p ? { projectId: p.id } : {});
      contextIndexStats.set(normalizeContextStats(res));
      contextIndexError.set("");
    } catch (err) {
      contextIndexError.set(String(err));
    }
  };

  const purgeContextIndex = async (): Promise<boolean> => {
    if (contextIndexBusy()) return false;
    contextIndexBusy.set(true);
    try {
      const p = project();
      await api("/context/index-stats", { ...(p ? { projectId: p.id } : {}), purge: true });
      await loadContextIndexStats();
      return true;
    } catch (err) {
      contextIndexError.set(String(err));
      return false;
    } finally {
      contextIndexBusy.set(false);
    }
  };

  const loadSystemInfo = async (): Promise<void> => {
    systemInfoBusy.set(true);
    try {
      const res = await api("/settings/system-info", {});
      systemInfo.set(res && typeof res === "object" ? (res as SystemInfo) : null);
      systemInfoError.set("");
    } catch (err) {
      systemInfoError.set(String(err));
    } finally {
      systemInfoBusy.set(false);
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
      applyCatalogData(data);
      if (data.settings && typeof data.settings === "object") {
        settings.set({ ...DEFAULT_SETTINGS, ...data.settings });
      }
      setNotice(`已保存 Provider ${input.id}`);
      return { ok: true, message: `已保存 Provider ${input.id}` };
    } catch (err) {
      return { ok: false, error: String(err) };
    }
  };

  const deleteProvider = async (id: string): Promise<ProviderActionResult> => {
    try {
      const data = await writeSettings({ deleteProvider: id });
      applyCatalogData(data);
      if (data.settings && typeof data.settings === "object") {
        settings.set({ ...DEFAULT_SETTINGS, ...data.settings });
      }
      setNotice(`已删除 Provider ${id}`);
      return { ok: true, message: `已删除 Provider ${id}` };
    } catch (err) {
      return { ok: false, error: String(err) };
    }
  };

  const importLegacyProviders = async (): Promise<ProviderActionResult> => {
    try {
      const data = await api("/providers/import", { merge: true });
      applyCatalogData(data);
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
  };

  const setThinkingLevel = (value: string) => {
    thinkingLevel.set(value);
  };

  const setModel = (value: string) => {
    model.set(value);
  };

  const activateProject = (p: Project) => {
    deps.resetProjectState();
    project.set(p);
  };

  const selectProject = (p: Project) => {
    if (project()?.id === p.id) return;
    activateProject(p);
    void saveSettings({ projectId: p.id });
    setNotice("");
  };

  const openProject = async () => {
    try {
      const picked = await api("/pick_project");
      if (!picked.path) return;
      const p = (await api("/open_project", { path: picked.path })) as Project;
      activateProject(p);
      await refreshBootstrap();
      setNotice(`已打开项目 ${p.name}`);
    } catch (err) {
      setNotice("打开项目失败: " + String(err));
    }
  };

  /** Lightweight refresh of run/project lists after a run finishes. */
  const refreshRunLists = async () => {
    const request = ++listSeq;
    try {
      const data = await api("/bootstrap", { listsOnly: true });
      if (request !== listSeq) return;
      if (data.runs) runs.set(data.runs);
      if (data.projects) projects.set(data.projects);
    } catch {
      // the run itself is finished; a stale list refreshes on the next action
    }
  };

  const toggleTheme = () => {
    const next = colorScheme() === "dark" ? "light" : "dark";
    void saveSettings({ theme: next });
  };

  const completeOnboarding = async () => {
    onboardingOpen.set(false);
    await saveSettings({ onboardingDone: true });
  };

  return {
    refreshBootstrap, refreshRunLists, saveSettings, setModel, setThinkingLevel, selectProject, openProject, openPath, openProjectFile,
    refreshModels, saveProvider, deleteProvider, importLegacyProviders, toggleTheme, openSettings, clearSettingsSaveError,
    settingsSaving, settingsSaveError,
    mcpServers, mcpError, mcpBusy, loadMcpServers, saveMcpServer, deleteMcpServer, toggleMcpServer, testMcpServer, testMcpDraft, importMcpServers,
    approvalOverview, approvalOverviewBusy, approvalOverviewError, loadApprovalOverview, mutateApprovalOverview,
    contextIndexStats, contextIndexBusy, contextIndexError, loadContextIndexStats, purgeContextIndex,
    systemInfo, systemInfoBusy, systemInfoError, loadSystemInfo,
    completeOnboarding,
  };
}
