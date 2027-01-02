import { batch, colorScheme, setColorScheme, setTheme, signal } from "nsh";
import { api } from "../api";
import type { ApprovalMutation, Catalog, McpDraft, McpLocation, McpSaveRequest, SettingsRequest } from "../api/settings";
import type {
  ApprovalOverview,
  ContextIndexStats,
  McpServerInfo,
  Project,
  ProviderActionResult,
  ProviderInput,
  SystemInfo,
  ScopeStage,
  UiSettings,
} from "../types";
import { buildThemedAppTheme, codeThemeById, DEFAULT_CODE_THEME_ID } from "../lib/codeThemes";
import type { McpImportConfig, McpScope, SettingsSectionId } from "../lib/settings";
import { allowedSettingsSections, normalizeScope } from "../lib/scope";
import { DEFAULT_SETTINGS, type StoreCommands, type StoreCore } from "./core"; import { applyScopeSideEffects } from "./scope";
import { createPluginStore } from "./plugins"; import { t, setLocale } from "../i18n";
import themeJson from "../../theme.json";

export type SettingsPatch = {
  model?: string; scope?: ScopeStage;
  theme?: string;
  codeTheme?: string;
  language?: string;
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
export type McpSaveInput = Omit<McpSaveRequest, "workspace">;
export type SettingsActionResult = { ok: boolean; error?: string };
export type ProjectSelection = Pick<ReturnType<typeof createSettings>, "selectProject" | "refreshRunLists">;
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

type SettingsContext = Pick<StoreCore,
  "projects" | "runs" | "models" | "providers" | "settings" | "project" | "model" |
  "thinkingLevel" | "dataDir" | "appVersion" | "piDir" | "legacyPiDir" | "modelConfigError" |
  "backendOk" | "activeRuns" | "liveRuns" | "turns" | "threadId" | "busy" | "onboardingOpen" |
  "setNotice" | "missionConfirmMode" | "approvalPolicy" | "nav" | "settingsSection" | "executionMode" |
  "setModel" | "setThinkingLevel" | "setApprovalPolicy" | "setMissionConfirmMode" | "setProject" |
  "replaceRuns" | "mergeLiveRuns" | "addActiveRuns" | "selectSettingsSection" | "setSettingsOpen" |
  "setOnboardingOpen" | "navigate" | "setExecutionMode"
> & {
  commands: Pick<StoreCommands,
    "appVersion" | "backendOk" | "dataDir" | "legacyPiDir" | "modelConfigError" | "models" |
    "piDir" | "projects" | "providers" | "settings"
  >;
};

/** Bootstrap, persisted preferences, model catalogue and project switching. */
export function createSettings(core: SettingsContext, deps: {
  resetProjectState: () => void;
  activateProjectOverview: (project: Project, reopen?: boolean) => void;
}) {
  const commands = core.commands;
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

  const { plugins, pluginsBusy, pluginsError, loadPlugins, setPluginEnabled, setPluginConfig } = createPluginStore((enabled) => commands.settings.set({ ...settings(), contextMode: enabled }));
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

  const applyCatalogData = (data: Catalog & { legacyPiDir?: string }) => {
    if (Array.isArray(data.models)) commands.models.set(data.models);
    if (Array.isArray(data.providers)) commands.providers.set(data.providers);
    if (data.modelConfigError !== undefined) commands.modelConfigError.set(typeof data.modelConfigError === "string" ? data.modelConfigError : null);
    if (typeof data.piDir === "string" && data.piDir !== "") commands.piDir.set(data.piDir);
    if (typeof data.legacyPiDir === "string") commands.legacyPiDir.set(data.legacyPiDir);
  };

  let bootstrapped = false;
  let bootstrapSeq = 0;
  let projectChoice = 0;
  let listSeq = 0;
  let settingsQueue: Promise<void> = Promise.resolve();
  const writeSettings = (payload: SettingsRequest) => {
    const next = settingsQueue.then(
      () => api("/settings", payload),
      () => api("/settings", payload),
    );
    settingsQueue = next.then(() => undefined, () => undefined);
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
        commands.projects.set(data.projects || []);
        core.replaceRuns(data.runs || []);
      }
      const nextProjects = projects();
      applyCatalogData(data);
      commands.dataDir.set(data.dataDir || "");
      commands.appVersion.set(data.appVersion || "");
      commands.backendOk.set(true);
      if (savedAt === saveSeq && !inFlightCount) {
        commands.settings.set({ ...DEFAULT_SETTINGS, ...(data.settings || {}) });
      }
      if (!bootstrapped) {
        bootstrapped = true;
        const nextSettings = settings();
        core.setModel(nextSettings.model || "auto");
        core.setThinkingLevel(nextSettings.thinkingLevel || "medium");
        core.setApprovalPolicy(nextSettings.defaultApprovalPolicy || "allow");
        if (isMissionConfirmMode(nextSettings.missionConfirmMode)) core.setMissionConfirmMode(nextSettings.missionConfirmMode);
        applyThemeScheme(nextSettings.theme);
        applyCodeTheme(nextSettings.codeTheme);
        setLocale(nextSettings.language);
        const saved = nextProjects.find((p) => p.id === nextSettings.projectId);
        if (!project() && nextProjects.length) activateProject(saved || nextProjects[0]);
        const initial = data.live || {};
        const runningIds = Object.keys(initial).filter((id) => initial[id]?.running);
        if (runningIds.length) {
          core.mergeLiveRuns(initial);
          core.addActiveRuns(runningIds);
        }
      } else {
        const cur = project();
        const fresh = cur ? nextProjects.find((p) => p.id === cur.id) : undefined;
        if (fresh && fresh.root !== cur?.root) activateProject(fresh);
        else if (fresh) core.setProject(fresh);
      }
    } catch (err) {
      if (request !== bootstrapSeq) return;
      commands.backendOk.set(false);
      setNotice(t("error.connectBackendFailed") + String(err));
    }
  };

  // Optimistic immediate persistence: serializes writes, ignores stale responses, rolls back on failure.
  let saveSeq = 0;
  let inFlightCount = 0;

  const applySideEffects = (patch: SettingsPatch) => {
    if (patch.scope !== undefined) applyScopeSideEffects(core, patch.scope);
    if (patch.theme !== undefined) applyThemeScheme(patch.theme);
    if (patch.codeTheme !== undefined) applyCodeTheme(patch.codeTheme);
    if (patch.language !== undefined) setLocale(patch.language);
    if (patch.missionConfirmMode && isMissionConfirmMode(patch.missionConfirmMode)) {
      core.setMissionConfirmMode(patch.missionConfirmMode);
    }
    const freshConversation = turns().length === 0 && !threadId() && !busy();
    if (freshConversation) {
      if (patch.defaultApprovalPolicy && (patch.defaultApprovalPolicy === "allow" || patch.defaultApprovalPolicy === "ask" || patch.defaultApprovalPolicy === "readonly")) {
        core.setApprovalPolicy(patch.defaultApprovalPolicy);
      }
      if (patch.model !== undefined) core.setModel(patch.model || "auto");
      if (patch.thinkingLevel !== undefined) core.setThinkingLevel(patch.thinkingLevel || "medium");
    }
  };

  const saveSettings = async (patch: SettingsPatch): Promise<boolean> => {
    const seq = ++saveSeq;
    const prevSettings = settings();
    const prevApproval = approvalPolicy();
    const prevModel = model();
    const prevThinking = thinkingLevel();
    commands.settings.set({ ...prevSettings, ...patch });
    applySideEffects(patch);

    inFlightCount += 1;
    settingsSaving.set(true);
    settingsSaveError.set("");
    try {
      const data = await writeSettings(patch);
      applyCatalogData(data);
      if (seq === saveSeq && data.settings && typeof data.settings === "object") {
        const next: UiSettings = { ...DEFAULT_SETTINGS, ...data.settings };
        commands.settings.set(next);
        if (next.theme === "light" || next.theme === "dark" || next.theme === "system") applyThemeScheme(next.theme);
        applyCodeTheme(next.codeTheme);
        setLocale(next.language);
        if (isMissionConfirmMode(next.missionConfirmMode)) core.setMissionConfirmMode(next.missionConfirmMode);
      }
      return true;
    } catch (err) {
      if (seq === saveSeq) {
        commands.settings.set(prevSettings);
        applyThemeScheme(prevSettings.theme);
        applyCodeTheme(prevSettings.codeTheme);
        setLocale(prevSettings.language);
        if (isMissionConfirmMode(prevSettings.missionConfirmMode)) core.setMissionConfirmMode(prevSettings.missionConfirmMode);
        core.setApprovalPolicy(prevApproval);
        core.setModel(prevModel);
        core.setThinkingLevel(prevThinking);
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

  const setScope = async (scope: ScopeStage): Promise<boolean> => saveSettings({ scope: normalizeScope(scope) });

  const selectSettingsSection = (section: SettingsSectionId) => {
    core.selectSettingsSection(
      allowedSettingsSections(settings().scope).includes(section) ? section : "general",
    );
  };

  const openSettings = (section?: SettingsSectionId) => {
    if (section) selectSettingsSection(section);
    settingsSaveError.set("");
    core.setSettingsOpen(true);
  };

  const closeSettings = () => {
    settingsSaveError.set("");
    core.setSettingsOpen(false);
  };

  const clearSettingsSaveError = () => {
    settingsSaveError.set("");
  };

  const mcpLocation = (scope: McpScope): McpLocation => {
    if (scope === "global") return { scope };
    const workspace = project()?.root;
    if (!workspace) throw new Error(t("settings.openProjectMcpFirst"));
    return { scope, workspace };
  };

  const saveMcpServer = async (input: McpSaveInput): Promise<SettingsActionResult> => {
    try {
      const body: McpSaveRequest = {
        name: input.name.trim(),
        command: input.command.trim(),
        args: input.args,
        enabled: input.enabled,
        ...mcpLocation(input.scope),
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
      await api("/mcp/delete", { name: input.name, ...mcpLocation(input.scope) });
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
      await api("/mcp/toggle", { name: server.name, enabled, ...mcpLocation(scope) });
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
      const res = await api("/mcp/test", { name: server.name, ...mcpLocation(scope) });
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
      const body: McpDraft = {
        command: input.command.trim(),
        args: input.args,
        ...mcpLocation(input.scope),
      };
      if (input.env !== undefined) body.env = input.env;
      if (input.useSavedEnvFor) body.useSavedEnvFor = input.useSavedEnvFor;
      const res = await api("/mcp/test", body);
      if (res.ok === false) {
        return { ok: false, tools: [], error: typeof res.error === "string" ? res.error : t("status.connectionFailed") };
      }
      const tools = Array.isArray(res.tools) ? res.tools.filter((t: unknown): t is string => typeof t === "string") : [];
      return { ok: true, tools };
    } catch (err) {
      return { ok: false, tools: [], error: String(err) };
    }
  };

  const importMcpServers = async (input: {
    scope: McpScope;
    config: McpImportConfig;
    overwrite: boolean;
  }): Promise<{ ok: boolean; imported?: string[]; skipped?: string[]; error?: string }> => {
    try {
      const res = await api("/mcp/import", {
        config: input.config,
        overwrite: input.overwrite,
        ...mcpLocation(input.scope),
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
      const res = await api("/approvals/overview");
      approvalOverview.set(normalizeApprovalOverview(res));
      approvalOverviewError.set("");
    } catch (err) {
      approvalOverviewError.set(String(err));
    }
  };

  const mutateApprovalOverview = async (body: ApprovalMutation): Promise<boolean> => {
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
      const res = await api("/settings/system-info");
      systemInfo.set(res && typeof res === "object" ? res : null);
      systemInfoError.set("");
    } catch (err) {
      systemInfoError.set(String(err));
    } finally {
      systemInfoBusy.set(false);
    }
  };

  const openPath = async (path: string): Promise<string | null> => {
    if (!path) return t("error.pathEmpty");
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
    if (err) setNotice(t("error.openFileFailed") + err);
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
        commands.settings.set({ ...DEFAULT_SETTINGS, ...data.settings });
      }
      setNotice(t("settings.providerSavedTitle", { id: input.id }));
      return { ok: true, message: t("settings.providerSavedTitle", { id: input.id }) };
    } catch (err) {
      return { ok: false, error: String(err) };
    }
  };

  const deleteProvider = async (id: string): Promise<ProviderActionResult> => {
    try {
      const data = await writeSettings({ deleteProvider: id });
      applyCatalogData(data);
      if (data.settings && typeof data.settings === "object") {
        commands.settings.set({ ...DEFAULT_SETTINGS, ...data.settings });
      }
      setNotice(t("settings.providerDeleted", { id }));
      return { ok: true, message: t("settings.providerDeleted", { id }) };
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
        ? t("settings.mcp.importedProvidersNotice", { imported, skipped })
        : t("settings.providersImported", { imported });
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
    core.setThinkingLevel(value);
  };

  const setModel = (value: string) => {
    core.setModel(value);
  };

  const activateProject = (p: Project, reopen = false) => {
    const changed = project()?.id !== p.id || project()?.root !== p.root;
    // Tree loading reacts immediately to cache invalidation and needs the new root in the same update.
    batch(() => {
      if (changed && project()) deps.resetProjectState();
      if (changed) core.setProject(p);
      deps.activateProjectOverview(p, reopen);
    });
  };

  const selectProject = (p: Project) => {
    if (project()?.id === p.id && project()?.root === p.root) return;
    projectChoice += 1;
    activateProject(p);
    void saveSettings({ projectId: p.id });
    setNotice("");
  };

  const openProject = async () => {
    const choice = ++projectChoice;
    try {
      const picked = await api("/pick_project");
      if (!picked.path || choice !== projectChoice) return;
      const p = await api("/open_project", { path: picked.path });
      if (choice !== projectChoice) {
        // The native open route also remembers the last folder.
        const selected = project();
        if (selected) void saveSettings({ projectId: selected.id });
        return;
      }
      activateProject(p, true);
      await refreshBootstrap();
      if (choice !== projectChoice) return;
      setNotice(t("project.opened", { name: p.name }));
    } catch (err) {
      if (choice === projectChoice) setNotice(t("error.openProjectFailed") + String(err));
    }
  };

  /** Refresh the run and project lists after a run finishes or a directory is rebound. */
  const refreshRunLists = async () => {
    const request = ++listSeq;
    try {
      const data = await api("/bootstrap", { listsOnly: true });
      if (request !== listSeq) return;
      if (data.runs) core.replaceRuns(data.runs);
      if (data.projects) commands.projects.set(data.projects);
    } catch {
      // The write succeeded. A stale list refreshes on the next action.
    }
  };

  const toggleTheme = () => {
    const next = colorScheme() === "dark" ? "light" : "dark";
    void saveSettings({ theme: next });
  };

  const completeOnboarding = async () => {
    core.setOnboardingOpen(false);
    await saveSettings({ onboardingDone: true });
  };

  const closeOnboarding = () => {
    core.setOnboardingOpen(false);
  };

  return {
    refreshBootstrap, refreshRunLists, saveSettings, setScope, setModel, setThinkingLevel, selectProject, openProject, openPath, openProjectFile,
    refreshModels, saveProvider, deleteProvider, importLegacyProviders, toggleTheme, openSettings, closeSettings,
    selectSettingsSection, clearSettingsSaveError,
    settingsSaving, settingsSaveError,
    mcpServers, mcpError, mcpBusy, loadMcpServers, saveMcpServer, deleteMcpServer, toggleMcpServer, testMcpServer, testMcpDraft, importMcpServers,
    approvalOverview, approvalOverviewBusy, approvalOverviewError, loadApprovalOverview, mutateApprovalOverview,
    contextIndexStats, contextIndexBusy, contextIndexError, loadContextIndexStats, purgeContextIndex, plugins, pluginsBusy, pluginsError, loadPlugins, setPluginEnabled, setPluginConfig, systemInfo, systemInfoBusy, systemInfoError, loadSystemInfo,
    completeOnboarding, closeOnboarding,
  };
}
