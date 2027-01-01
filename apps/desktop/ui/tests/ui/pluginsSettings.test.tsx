import type { App } from "nsh/test";
import type { PluginInfo, UiSettings } from "../../src/types";
import type { ForgeMock } from "../support/forgeMock";
import { describe, expect, test } from "nsh/test";
import { setLocale } from "../../src/i18n";
import { zh } from "../../src/i18n/locales/zh";
import { en } from "../../src/i18n/locales/en";
import {
  DEFAULT_UI_SETTINGS,
  createForgeMock,
  openForge,
  textIncludes,
  waitText,
} from "../support/forgeMock";

const PROJECT = { id: "proj-1", name: "demo", root: "/tmp/demo-project", updatedAt: 1 };
const CONTEXT_DESC = "Indexes large files and long command output locally so the model reads previews and searches on demand.";
const LAYERFS_DESC = "Isolates each task in its own LayerFS workspace so writes stay off the shared tree.";

const zhTable = zh as Record<string, string>;
const enTable = en as Record<string, string>;
const keySet = new Set<string>(Object.keys(zh));

function baseSettings(overrides: Partial<UiSettings> = {}): UiSettings {
  return { ...DEFAULT_UI_SETTINGS, ...overrides };
}

function enForZh(zhText: string): string {
  const key = Object.keys(zh).find((k) => (zh as Record<string, string>)[k] === zhText);
  return key ? (en as Record<string, string>)[key] : zhText;
}

function englishIssues(app: { texts(): string[] }): string[] {
  const issues: string[] = [];
  for (const raw of app.texts()) {
    const text = raw.trim();
    if (!text) continue;
    if (/[\u4e00-\u9fff]/.test(text) && text !== "简体中文") issues.push(`CJK:${text.slice(0, 70)}`);
    if (keySet.has(text) || text.split(" · ").some((part) => keySet.has(part.trim()))) {
      issues.push(`KEY:${text.slice(0, 60)}`);
    }
  }
  return issues;
}

function builtinPlugins(contextEnabled = false): PluginInfo[] {
  return [
    {
      id: "context-mode",
      name: "Context Mode",
      version: "1.0.0",
      description: CONTEXT_DESC,
      category: "context",
      enabled: contextEnabled,
      defaultEnabled: false,
      source: "builtin",
      tools: [
        { name: "ctx_execute", description: "Execute code and index large output.", readonly: false, requiresExec: true },
        { name: "ctx_batch", description: "Run several context operations in one call.", readonly: false, requiresExec: true },
        { name: "ctx_index", description: "Index a file or text for later search.", readonly: true, requiresExec: false },
        { name: "ctx_search", description: "Search indexed sources.", readonly: true, requiresExec: false },
        { name: "ctx_resume", description: "Resume a previous context session.", readonly: true, requiresExec: false },
        { name: "ctx_stats", description: "Show context index statistics.", readonly: true, requiresExec: false },
        { name: "ctx_doctor", description: "Diagnose context index health.", readonly: true, requiresExec: false },
        { name: "ctx_purge", description: "Remove indexed data.", readonly: false, requiresExec: true },
      ],
      isolation: null,
    },
    {
      id: "layerfs",
      name: "LayerFS Isolation",
      version: "1.0.0",
      description: LAYERFS_DESC,
      category: "isolation",
      enabled: true,
      defaultEnabled: true,
      source: "builtin",
      tools: [],
      isolation: {
        mode: "layerfs",
        protocol: "layerfs-cli",
        aliases: ["layer-fs"],
        priority: 10,
        available: true,
      },
    },
  ];
}

function setupPluginMock(options: { language?: string; contextEnabled?: boolean; failSet?: boolean } = {}) {
  const state = {
    plugins: builtinPlugins(options.contextEnabled ?? false),
    purged: false,
    failSet: options.failSet ?? false,
  };
  const mock = createForgeMock({
    bootstrap: {
      projects: [PROJECT],
      settings: baseSettings({ language: options.language ?? "zh", contextMode: options.contextEnabled ?? false }),
    },
    routes: {
      "/plugins": () => ({ plugins: state.plugins, errors: [] }),
      "/plugins/set": (body) => {
        if (state.failSet) throw new Error("plugin toggle failed");
        const plugin = state.plugins.find((item) => item.id === body.id);
        if (!plugin) throw new Error("Unknown plugin: " + body.id);
        plugin.enabled = body.enabled;
        return { plugins: state.plugins, errors: [] };
      },
      "/context/index-stats": (body) => {
        if (body.purge) state.purged = true;
        return {
          ok: true,
          hasProject: true,
          projectName: "demo",
          root: "/tmp/demo-project",
          sourceCount: state.purged ? 0 : 24,
          chunkCount: state.purged ? 0 : 312,
          indexedBytes: state.purged ? 0 : 1_800_000,
          returnedBytes: state.purged ? 0 : 280_000,
        };
      },
    },
  });
  return { mock, state };
}

async function openContextTab(mock: ForgeMock, prompt = "今天想让 Forge 做什么？"): Promise<App> {
  const app = await openForge(mock);
  await waitText(app, prompt);
  await app.press("id:settings-open");
  await app.waitFor("id:settings-tab-context");
  await app.press("id:settings-tab-context");
  return app;
}

describe("Settings plugins", () => {
  test("UI-01 renders the plugin group and builtin plugin rows with switches", async () => {
    setLocale("zh");
    expect(zhTable["settings.pluginsTitle"]).toBeTruthy();
    const title = zhTable["settings.pluginsTitle"]!;
    const { mock } = setupPluginMock();
    const app = await openContextTab(mock);

    await app.waitFor("id:plugin-toggle-context-mode");
    await app.waitFor("id:plugin-toggle-layerfs");
    await waitText(app, title);
    await waitText(app, "Context Mode");
    await waitText(app, "LayerFS Isolation");
    await waitText(app, CONTEXT_DESC);
    await waitText(app, LAYERFS_DESC);

    expect(mock.count("/plugins") >= 1).toBe(true);
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-context-mode")?.checked === "false");
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-layerfs")?.checked === "true");
    expect(app.enabled("id:plugin-toggle-context-mode")).toBe(true);
    expect(app.enabled("id:plugin-toggle-layerfs")).toBe(true);
  });

  test("UI-02 toggles Context Mode through /plugins/set and leaves LayerFS enabled", async () => {
    setLocale("zh");
    const { mock, state } = setupPluginMock();
    const app = await openContextTab(mock);

    await app.waitFor("id:plugin-toggle-layerfs");
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-context-mode")?.checked === "false");
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-layerfs")?.checked === "true");

    await app.press("id:plugin-toggle-context-mode");
    await app.waitUntil(() => mock.count("/plugins/set") === 1);
    expect(mock.last("/plugins/set")!.body).toEqual({ id: "context-mode", enabled: true });

    await app.waitUntil(() => app.accessibility("id:plugin-toggle-context-mode")?.checked === "true");
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-layerfs")?.checked === "true");
    expect(app.accessibility("id:plugin-toggle-layerfs")?.checked).toBe("true");
    expect(state.plugins.find((p) => p.id === "context-mode")!.enabled).toBe(true);
    expect(state.plugins.find((p) => p.id === "layerfs")!.enabled).toBe(true);
    expect(mock.calls.filter((call) => call.route === "/plugins/set").length).toBe(1);
  });

  test("UI-03 English locale renders plugin labels and descriptions without Chinese or leaked keys", async () => {
    setLocale("zh");
    try {
      expect(enTable["settings.pluginsTitle"]).toBeTruthy();
      const title = enTable["settings.pluginsTitle"]!;
      const { mock } = setupPluginMock({ language: "en" });
      const app = await openContextTab(mock, enForZh("今天想让 Forge 做什么？"));

      await app.waitFor("id:plugin-toggle-context-mode");
      await app.waitFor("id:plugin-toggle-layerfs");
      await waitText(app, title);
      await waitText(app, CONTEXT_DESC);
      await waitText(app, LAYERFS_DESC);
      await waitText(app, "312");

      const issues = englishIssues(app);
      expect(issues.join(" || ")).toBe("");
    } finally {
      setLocale("zh");
    }
  });

  test("UI-04 rolls back a failed plugin toggle while context stats and purge keep working", async () => {
    setLocale("zh");
    const { mock, state } = setupPluginMock({ failSet: true });
    const app = await openContextTab(mock);

    await waitText(app, "312");
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-context-mode")?.checked === "false");
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-layerfs")?.checked === "true");

    await app.press("id:plugin-toggle-context-mode");
    await app.waitUntil(() => mock.count("/plugins/set") === 1);
    expect(mock.last("/plugins/set")!.body).toEqual({ id: "context-mode", enabled: true });
    await app.waitUntil(() => textIncludes(app, "plugin toggle failed"));
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-context-mode")?.checked === "false");
    expect(app.accessibility("id:plugin-toggle-layerfs")?.checked).toBe("true");
    expect(state.plugins.find((p) => p.id === "context-mode")!.enabled).toBe(false);
    expect(state.plugins.find((p) => p.id === "layerfs")!.enabled).toBe(true);

    await app.press("id:context-purge-index");
    await app.waitFor("id:context-purge-confirm");
    await app.press("id:context-purge-confirm");
    await app.waitUntil(() => state.purged && app.count("id:context-purge-confirm") === 0);
    expect(mock.calls.some((call) => call.route === "/context/index-stats" && call.body.purge === true)).toBe(true);
    await app.waitUntil(() => mock.count("/context/index-stats") >= 3);
  });
});
