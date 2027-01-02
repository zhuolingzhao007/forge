import type { App } from "nsh/test";
import type { PluginInfo, UiSettings } from "../../src/types";
import type { ForgeMock } from "../support/forgeMock";
import { describe, expect, test } from "nsh/test";
import { setLocale } from "../../src/i18n";
import {
  DEFAULT_UI_SETTINGS,
  createForgeMock,
  openForge,
  waitText,
} from "../support/forgeMock";

const PROJECT = { id: "proj-1", name: "demo", root: "/tmp/demo-project", updatedAt: 1 };

function baseSettings(overrides: Partial<UiSettings> = {}): UiSettings {
  return { ...DEFAULT_UI_SETTINGS, ...overrides };
}

function setupPluginMock(options: { language?: string } = {}) {
  const state = {
    plugins: [
      {
        id: "codegraph",
        name: "Code Graph",
        version: "1.0.0",
        description: "Workspace symbol index",
        category: "engineering",
        enabled: true,
        defaultEnabled: true,
        source: "builtin",
        runtime: "builtin",
        permissions: [],
        compatible: true,
        incompatibleReason: null,
        settings: [],
        config: {},
        tools: [
          { name: "codegraph_context", description: "", readonly: true, requiresExec: false },
          { name: "codegraph_impact", description: "", readonly: true, requiresExec: false },
          { name: "engineering_context", description: "", readonly: true, requiresExec: false },
        ],
        isolation: null,
      },
    ] as PluginInfo[],
  };
  const mock = createForgeMock({
    bootstrap: {
      projects: [PROJECT],
      settings: baseSettings({ language: options.language ?? "zh" }),
    },
    routes: {
      "/plugins": () => ({ plugins: state.plugins, errors: [] }),
      "/plugins/set": (body) => {
        const target = state.plugins.find((item) => item.id === body.id);
        if (!target) throw new Error("Unknown plugin: " + body.id);
        target.enabled = body.enabled;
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

describe("Settings plugins", () => {
  test("UI-08 renders builtin Code Graph plugin and toggles it through /plugins/set", async () => {
    setLocale("zh");
    const { mock } = setupPluginMock();
    const app = await openContextTab(mock);

    await app.waitFor("id:plugin-toggle-codegraph");
    await waitText(app, "Code Graph");
    await waitText(app, "内置");
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-codegraph")?.checked === "true");
    expect(app.enabled("id:plugin-toggle-codegraph")).toBe(true);

    await app.press("id:plugin-toggle-codegraph");
    await app.waitUntil(() => mock.count("/plugins/set") === 1);
    expect(mock.last("/plugins/set")!.body).toEqual({ id: "codegraph", enabled: false });
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-codegraph")?.checked === "false");
    expect(app.accessibility("id:plugin-toggle-codegraph")?.checked).toBe("false");
  });
});
