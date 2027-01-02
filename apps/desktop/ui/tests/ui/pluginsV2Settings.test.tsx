import type { App } from "nsh/test";
import type { PluginInfo, UiSettings } from "../../src/types";
import type { ForgeMock } from "../support/forgeMock";
import { describe, expect, test } from "nsh/test";
import { setLocale } from "../../src/i18n";
import {
  DEFAULT_UI_SETTINGS,
  createForgeMock,
  openForge,
  textIncludes,
  waitText,
} from "../support/forgeMock";

const PROJECT = { id: "proj-1", name: "demo", root: "/tmp/demo-project", updatedAt: 1 };

function baseSettings(overrides: Partial<UiSettings> = {}): UiSettings {
  return { ...DEFAULT_UI_SETTINGS, ...overrides };
}

function plugin(overrides: Partial<PluginInfo> & Pick<PluginInfo, "id" | "name">): PluginInfo {
  return {
    version: "1.0.0",
    description: "",
    category: "tools",
    enabled: false,
    defaultEnabled: false,
    source: "builtin",
    tools: [],
    isolation: null,
    ...overrides,
  };
}

function setupPluginMock(plugins: PluginInfo[]) {
  const state = {
    plugins,
    failConfig: false,
  };
  const mock = createForgeMock({
    bootstrap: {
      projects: [PROJECT],
      settings: baseSettings({ language: "zh" }),
    },
    routes: {
      "/plugins": () => ({ plugins: state.plugins, errors: [] }),
      "/plugins/set": (body) => {
        const target = state.plugins.find((item) => item.id === body.id);
        if (!target) throw new Error("Unknown plugin: " + body.id);
        target.enabled = body.enabled;
        return { plugins: state.plugins, errors: [] };
      },
      "/plugins/config": (body) => {
        if (state.failConfig) throw new Error("plugin config failed");
        const target = state.plugins.find((item) => item.id === body.id);
        if (!target) throw new Error("Unknown plugin: " + body.id);
        target.config = { ...(target.config ?? {}), [body.key]: body.value };
        return { plugins: state.plugins, errors: [] };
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

describe("Settings plugins v2", () => {
  test("UI-05 renders external process labels, permissions, and incompatible reason with a disabled switch", async () => {
    setLocale("zh");
    const { mock } = setupPluginMock([
      plugin({
        id: "ext-demo",
        name: "Ext Demo",
        description: "External demo plugin",
        source: "user",
        runtime: "process",
        permissions: ["tools", "host.storage"],
        compatible: true,
        incompatibleReason: null,
        settings: [],
        config: {},
      }),
      plugin({
        id: "old-plugin",
        name: "Old Plugin",
        description: "Incompatible demo plugin",
        runtime: "builtin",
        permissions: [],
        compatible: false,
        incompatibleReason: "requires Forge >=99.0.0",
        settings: [],
        config: {},
      }),
    ]);
    const app = await openContextTab(mock);

    await app.waitFor("id:plugin-toggle-ext-demo");
    await app.waitFor("id:plugin-toggle-old-plugin");
    await waitText(app, "Ext Demo");
    await waitText(app, "Old Plugin");
    await waitText(app, "外部进程");
    await waitText(app, "tools, host.storage");
    await waitText(app, "requires Forge >=99.0.0");

    expect(app.enabled("id:plugin-toggle-ext-demo")).toBe(true);
    expect(app.enabled("id:plugin-toggle-old-plugin")).toBe(false);

    await app.press("id:plugin-toggle-old-plugin");
    expect(mock.count("/plugins/set")).toBe(0);
    await app.waitUntil(() => app.enabled("id:plugin-toggle-old-plugin") === false);
    expect(mock.count("/plugins/set")).toBe(0);
  });

  test("UI-06 toggles a boolean plugin setting through /plugins/config and rolls back on failure", async () => {
    setLocale("zh");
    const { mock, state } = setupPluginMock([
      plugin({
        id: "ext-demo",
        name: "Ext Demo",
        description: "External demo plugin",
        source: "user",
        runtime: "process",
        permissions: ["tools"],
        compatible: true,
        incompatibleReason: null,
        settings: [
          {
            key: "verbose",
            label: "Verbose",
            description: "",
            kind: "boolean",
            default: false,
            options: [],
            secret: false,
          },
        ],
        config: { verbose: false },
      }),
    ]);
    const app = await openContextTab(mock);

    await app.waitFor("id:plugin-setting-ext-demo-verbose");
    await app.waitUntil(() => app.accessibility("id:plugin-setting-ext-demo-verbose")?.checked === "false");
    expect(app.enabled("id:plugin-setting-ext-demo-verbose")).toBe(true);

    await app.press("id:plugin-setting-ext-demo-verbose");
    await app.waitUntil(() => mock.count("/plugins/config") === 1);
    expect(mock.last("/plugins/config")!.body).toEqual({ id: "ext-demo", key: "verbose", value: true });
    await app.waitUntil(() => app.accessibility("id:plugin-setting-ext-demo-verbose")?.checked === "true");
    expect(state.plugins[0].config).toEqual({ verbose: true });

    state.failConfig = true;
    await app.press("id:plugin-setting-ext-demo-verbose");
    await app.waitUntil(() => mock.count("/plugins/config") === 2);
    expect(mock.last("/plugins/config")!.body).toEqual({ id: "ext-demo", key: "verbose", value: false });
    await app.waitUntil(() => textIncludes(app, "plugin config failed"));
    await app.waitUntil(() => app.accessibility("id:plugin-setting-ext-demo-verbose")?.checked === "true");
    expect(state.plugins[0].config).toEqual({ verbose: true });
  });

  test("UI-07 legacy plugin fixture without v2 fields still renders and toggles through /plugins/set", async () => {
    setLocale("zh");
    const { mock } = setupPluginMock([
      plugin({
        id: "legacy-plugin",
        name: "Legacy Plugin",
        description: "Legacy plugin description",
        enabled: false,
      }),
    ]);
    const app = await openContextTab(mock);

    await app.waitFor("id:plugin-toggle-legacy-plugin");
    await waitText(app, "Legacy Plugin");
    await waitText(app, "Legacy plugin description");
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-legacy-plugin")?.checked === "false");
    expect(app.enabled("id:plugin-toggle-legacy-plugin")).toBe(true);

    await app.press("id:plugin-toggle-legacy-plugin");
    await app.waitUntil(() => mock.count("/plugins/set") === 1);
    expect(mock.last("/plugins/set")!.body).toEqual({ id: "legacy-plugin", enabled: true });
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-legacy-plugin")?.checked === "true");
    expect(mock.count("/plugins/config")).toBe(0);
  });
});
