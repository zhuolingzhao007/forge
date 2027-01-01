import type { UiSettings } from "../../src/types";
import { describe, expect, test } from "nsh/test";
import {
  DEFAULT_UI_SETTINGS,
  EMPTY_CATALOG,
  type BootstrapOverrides,
  type MockRoutes,
  createForgeMock,
  openForge,
  textIncludes,
  waitText,
} from "../support/forgeMock";

const EMPTY_OBSERVABILITY = {
  summary: {
    runs: 0,
    costUsd: 0,
    inputTokens: 0,
    outputTokens: 0,
    cacheReadTokens: 0,
    cacheWriteTokens: 0,
    reasoningTokens: 0,
    totalTokens: 0,
    cacheHitRate: 0,
    modelRequests: 0,
    modelInferenceWallMs: 0,
    toolCalls: 0,
    failedToolCalls: 0,
    duplicateFileReads: 0,
    duplicateCommands: 0,
    editConflicts: 0,
    filesChanged: 0,
    resourceWaitMs: 0,
  },
  runs: [],
  selectedRunId: null,
  requests: [],
};

function emptyPageRoutes(): MockRoutes {
  return {
    "/observability": EMPTY_OBSERVABILITY,
    "/knowledge": { items: [], experiences: [], instructions: [], lastManifest: null, playbook: null },
    "/mcp/servers": { servers: [] },
    "/lab/candidates": { candidates: [] },
    "/lab/releases": { bundles: [], active: [] },
    "/fabric/snapshots": { snapshots: [] },
    "/fabric/layers": { layers: [] },
    "/evolution/opportunities": { opportunities: [] },
    "/evolution/proposals": { proposals: [] },
    "/evolution/experiments": { experiments: [] },
    "/evolution/active": { active: [] },
    "/evolution/promotions": { promotions: [] },
    "/evolution/effectiveness": { rows: [] },
    "/evolution/scan": { opportunities: [] },
  };
}

async function openShell(routes: MockRoutes = {}, bootstrap: BootstrapOverrides = {}) {
  const mock = createForgeMock({ bootstrap, routes: { ...emptyPageRoutes(), ...routes } });
  const app = await openForge(mock);
  await waitText(app, "今天想让 Forge 做什么？");
  return { mock, app };
}

describe("App shell and navigation", () => {
  test("cancel preserves code map state and switching projects resets the query and reloads the map", async () => {
    const first = { id: "a", name: "Alpha", root: "/tmp/alpha" };
    const second = { id: "b", name: "Beta", root: "/tmp/beta" };
    const { app, mock } = await openShell({
      "/graph/map": ({ workspace }) => {
        const isFirst = workspace === first.root;
        return {
          metadata: { source_snapshot: null, graph_revision: 1, providers: ["local"], freshness: "current", incomplete_reasons: [] },
          scope: "", unresolved_imports: 0, truncated: false, edges: [],
          nodes: [{
            id: isFirst ? "node-alpha" : "node-beta", kind: "module", label: isFirst ? first.name : second.name,
            path: "app.ts", summary: null, summary_source: null, layer: 0, file_count: 1, test_file_count: 0,
            cyclic: false, top_files: [], external_deps: [], commands: [],
          }],
        };
      },
      "/graph/search": () => ({
        metadata: { source_snapshot: null, graph_revision: 1, providers: [], freshness: "current", incomplete_reasons: [] },
        truncated: false,
        symbols: [],
      }),
      "/pick_project": { path: null },
      "/open_project": second,
    }, { projects: [first, second] });
    await app.press("id:nav-graph");
    await app.waitFor("id:code-map-node-node-alpha");
    const mapCalls = mock.count("/graph/map");
    await app.type("id:graph-search", "Alpha");
    expect(mock.count("/graph/map")).toBe(mapCalls);
    await app.press("id:settings-open");
    await app.press("id:settings-switch-project");
    await app.waitUntil(() => mock.count("/pick_project") === 1);
    await app.press("id:settings-close");
    expect(app.value("id:graph-search")).toBe("Alpha");
    expect(app.shows("id:code-map-node-node-alpha")).toBe(true);

    mock.set("/pick_project", { path: second.root });
    await app.press("id:settings-open");
    await app.press("id:settings-switch-project");
    await app.waitUntil(() => mock.last("/graph/map")?.body.workspace === second.root);
    await app.press("id:settings-close");
    await app.waitFor("id:code-map-node-node-beta");
    expect(app.value("id:graph-search")).toBe("");
    expect(app.shows("id:code-map-node-node-alpha")).toBe(false);
  });

  test("renders the workbench with sidebar groups and chat empty state", async () => {
    const { mock, app } = await openShell();
    expect(textIncludes(app, "Forge")).toBe(true);
    expect(textIncludes(app, "工作台")).toBe(true);
    expect(textIncludes(app, "今天想让 Forge 做什么？")).toBe(true);
    expect(textIncludes(app, "还没有对话任务，发送一个任务开始使用。")).toBe(true);
    for (const label of ["新任务", "对话", "自动", "单 Agent", "多 Agent", "工程", "Git", "验证", "代码地图", "最近任务", "设置", "MCP"]) {
      expect(textIncludes(app, label)).toBe(true);
    }
    // Config, memory, metrics and governance destinations moved into Settings.
    expect(app.shows("id:nav-team")).toBe(true);
    for (const removed of ["runs", "knowledge", "skills", "cost", "fabric", "evolution", "lab"]) {
      expect(app.shows("id:nav-" + removed)).toBe(false);
    }
    expect(textIncludes(app, "后端未连接")).toBe(false);
    expect(mock.count("/bootstrap")).toBe(1);
  });

  test("sidebar footer opens Settings and MCP directly", async () => {
    const { app } = await openShell();
    await app.press("id:sidebar-settings");
    await app.waitFor("id:settings-close");
    expect(app.shows("id:settings-tab-general")).toBe(true);
    await app.press("id:settings-close");
    await app.waitUntil(() => !app.shows("id:settings-close"));

    await app.press("id:sidebar-mcp");
    await app.waitFor("id:mcp-add");
    expect(app.shows("id:mcp-import-open")).toBe(true);
    await app.press("id:settings-close");
    await app.waitUntil(() => !app.shows("id:settings-close"));
  });

  test("every remaining workbench page and migrated Settings section renders its empty state", async () => {
    const { app } = await openShell();
    const steps: [string, string][] = [
      ["git", "先在对话页选择项目，再查看该项目的 Git 状态"],
      ["graph", "代码地图"],
      ["chat", "今天想让 Forge 做什么？"],
    ];
    for (const [nav, marker] of steps) {
      await app.press("id:nav-" + nav);
      await waitText(app, marker);
    }
    expect(app.shows("id:nav-verify")).toBe(false);
    // Task history stays reachable from "最近任务 → 全部" without a top-level tab.
    await app.press("id:runs-open-all");
    await waitText(app, "还没有任务记录");

    await app.press("id:sidebar-settings");
    await app.waitFor("id:settings-close");
    const sections: [string, string][] = [
      ["memory", "还没有知识条目"],
      ["skills", "0 个技能 · 内置 + 数据目录覆盖"],
      ["cost", "总览 · 最近 0 次运行"],
      ["fabric", "还没有虚拟层"],
      ["evolution", "还没有改进机会"],
      ["lab", "还没有候选"],
    ];
    for (const [sec, marker] of sections) {
      await app.press("id:settings-tab-" + sec);
      await waitText(app, marker);
    }
    await app.press("id:settings-close");
    await app.waitUntil(() => !app.shows("id:settings-close"));
  });
});

describe("Settings dialog", () => {
  test("Fabric captures the selected project and forks the new snapshot", async () => {
    const project = { id: "selected", name: "Demo", root: "/tmp/demo" };
    const snapshot = { id: "snap-1", project_id: project.id, root_tree: "tree-1", source: "full", created_at: 1 };
    const layer = {
      id: "layer-1", project_id: project.id, base_snapshot: snapshot.id, status: "active", revision: 1,
      overlay: {}, created_at: 1, updated_at: 1,
    };
    let captured = false;
    const { app, mock } = await openShell({
      "/fabric/capture": () => {
        captured = true;
        return { snapshot };
      },
      "/fabric/snapshots": () => ({ snapshots: captured ? [snapshot] : [] }),
      "/fabric/layer/fork": { layer },
      "/fabric/layer/diff": { layer, diff: { from: snapshot.id, to: layer.id, fingerprint: "forked", changes: [] } },
    }, { projects: [{ id: "other", name: "Other", root: "/tmp/other" }, project], settings: { projectId: project.id } });
    await app.press("id:settings-open");
    await app.press("id:settings-tab-fabric");
    await waitText(app, "还没有快照");
    await app.press("id:fabric-capture");
    await waitText(app, "tree tree-1");
    expect(mock.last("/fabric/capture")!.body).toEqual({ project_id: project.id });
    await app.press("id:fabric-fork");
    await waitText(app, "fingerprint forked");
    expect(mock.last("/fabric/layer/fork")!.body.snapshot_id).toBe(snapshot.id);
  });

  test("Fabric uses the selected layer for both the displayed diff and the write", async () => {
    const layers = ["a", "b"].map((id) => ({
      id, project_id: "selected", base_snapshot: "base", status: "active", revision: 1,
      overlay: {}, created_at: 1, updated_at: 1,
    }));
    const diff = (index: number) => ({ layer: layers[index], diff: { from: "base", to: layers[index].id, fingerprint: layers[index].id, changes: [] } });
    const { app, mock } = await openShell({
      "/fabric/layers": { layers },
      "/fabric/layer/diff": ({ layer_id }) => diff(layer_id === "a" ? 0 : 1),
      "/fabric/layer/write": ({ path, content }) => ({
        layer: layers[1], write: { path, content: "blob-id", size: content.length, revision: 2 },
      }),
    });
    await app.press("id:settings-open");
    await app.press("id:settings-tab-fabric");
    await app.waitFor("id:fabric-layer-a");
    await app.press("id:fabric-layer-a");
    await waitText(app, "fingerprint a");
    await app.press("id:fabric-layer-b");
    await waitText(app, "fingerprint b");
    await app.type("id:fabric-layer-content", "notes");
    expect(textIncludes(app, "fingerprint a")).toBe(false);
    await app.press("id:fabric-layer-write");
    await app.waitUntil(() => mock.count("/fabric/layer/write") === 1);
    expect(mock.last("/fabric/layer/write")!.body.layer_id).toBe("b");
  });

  test("switching sections disposes local forms and reloads only the active page", async () => {
    const { mock, app } = await openShell();
    await app.press("id:sidebar-mcp");
    await app.waitFor("id:mcp-add");
    await app.waitUntil(() => mock.count("/mcp/servers") === 1);
    await app.press("id:mcp-add");
    await app.waitFor("id:mcp-form-save");

    await app.press("id:settings-tab-team");
    await app.waitFor("id:team-goto-models");
    expect(app.shows("id:mcp-form-save")).toBe(false);
    expect(mock.count("/mcp/servers")).toBe(1);

    await app.press("id:settings-tab-mcp");
    await app.waitFor("id:mcp-add");
    await app.waitUntil(() => mock.count("/mcp/servers") === 2);
    expect(app.shows("id:mcp-form-save")).toBe(false);
  });

  test("opens on general, lazy-loads data sections on demand and closes", async () => {
    const { mock, app } = await openShell();
    await app.press("id:settings-open");
    await waitText(app, "外观");
    expect(textIncludes(app, "模型与供应商")).toBe(false);
    expect(textIncludes(app, "权限与安全")).toBe(true);
    expect(textIncludes(app, "MCP 服务器")).toBe(true);
    expect(textIncludes(app, "数据与诊断")).toBe(true);
    expect(mock.count("/mcp/servers")).toBe(0);

    await app.press("id:settings-tab-models");
    await waitText(app, "新对话默认值");
    await app.press("id:settings-tab-data");
    await waitText(app, "存储位置");
    expect(textIncludes(app, "Forge Desktop")).toBe(true);
    await app.waitUntil(() => mock.count("/settings/system-info") >= 1);
    await app.press("id:settings-tab-permissions");
    await waitText(app, "默认审批策略");
    await app.press("id:settings-tab-general");
    await waitText(app, "外观");

    await app.press("id:settings-close");
    await app.waitUntil(() => !app.shows("id:settings-close"));
  });

  test("persists toggles immediately without a dialog save button and rolls back on failure", async () => {
    let current: UiSettings = { ...DEFAULT_UI_SETTINGS };
    const pluginRows = () => [{
      id: "context-mode",
      name: "Context Mode",
      version: "1.0.0",
      description: "Context index plugin.",
      category: "context",
      enabled: current.contextMode,
      defaultEnabled: false,
      source: "builtin" as const,
      tools: [],
      isolation: null,
    }];
    const { mock, app } = await openShell({
      "/settings": (body) => {
        current = { ...current, ...body };
        return { ...EMPTY_CATALOG, settings: current };
      },
      "/plugins": () => ({ plugins: pluginRows(), errors: [] }),
      "/plugins/set": (body) => {
        current = { ...current, contextMode: body.enabled };
        return { plugins: pluginRows(), errors: [] };
      },
    });
    await app.press("id:settings-open");
    await waitText(app, "外观");
    await app.press("id:settings-theme-dark");
    await app.waitUntil(() => mock.count("/settings") >= 1);
    const body = mock.last("/settings")!.body;
    expect(body.theme).toBe("dark");
    expect(body.contextMode).toBeUndefined();
    expect(app.shows("id:settings-save")).toBe(false);
    expect(app.shows("id:settings-close")).toBe(true);

    await app.press("id:settings-tab-context");
    await app.waitFor("id:plugin-toggle-context-mode");
    await app.press("id:plugin-toggle-context-mode");
    await app.waitUntil(() => mock.count("/plugins/set") === 1);
    expect(mock.last("/plugins/set")!.body).toEqual({ id: "context-mode", enabled: true });
    await app.waitUntil(() => app.accessibility("id:plugin-toggle-context-mode")?.checked === "true");
    await app.waitUntil(() => textIncludes(app, "已开启"));

    mock.set("/plugins/set", () => {
      throw new Error("disk full");
    });
    await app.press("id:plugin-toggle-context-mode");
    await app.waitUntil(() => mock.count("/plugins/set") === 2);
    await app.waitUntil(() => textIncludes(app, "disk full"));
    expect(app.accessibility("id:plugin-toggle-context-mode")?.checked).toBe("true");
    expect(textIncludes(app, "已开启")).toBe(true);
    expect(textIncludes(app, "已关闭")).toBe(false);
  });
});

describe("Onboarding dialog", () => {
  test("auto-opens on first run, walks all steps and saves onboardingDone", async () => {
    const { mock, app } = await openShell(
      { "/settings": (body) => ({ ...EMPTY_CATALOG, settings: { ...DEFAULT_UI_SETTINGS, ...body } }) },
      { settings: { onboardingDone: false } },
    );
    await waitText(app, "欢迎使用 Forge");
    expect(textIncludes(app, "第 1 / 3 步")).toBe(true);
    expect(textIncludes(app, "跳过引导")).toBe(true);
    await app.press("id:onboarding-next");
    await waitText(app, "连接工作区与运行时");
    expect(textIncludes(app, "第 2 / 3 步")).toBe(true);
    await app.press("id:onboarding-next");
    await waitText(app, "开始第一个任务");
    expect(textIncludes(app, "第 3 / 3 步")).toBe(true);
    await app.press("id:onboarding-done");
    await app.waitUntil(() => mock.count("/settings") >= 1);
    expect(mock.last("/settings")!.body.onboardingDone).toBe(true);
    await app.waitUntil(() => !textIncludes(app, "跳过引导"));
  });

  test("skip closes the dialog and records onboardingDone", async () => {
    const { mock, app } = await openShell(
      { "/settings": (body) => ({ ...EMPTY_CATALOG, settings: { ...DEFAULT_UI_SETTINGS, ...body } }) },
      { settings: { onboardingDone: false } },
    );
    await waitText(app, "欢迎使用 Forge");
    await app.press("id:onboarding-skip");
    await app.waitUntil(() => mock.count("/settings") >= 1);
    expect(mock.last("/settings")!.body.onboardingDone).toBe(true);
    await app.waitUntil(() => !textIncludes(app, "跳过引导"));
  });

  test("does not auto-open when onboarding is already done", async () => {
    const { app } = await openShell();
    await app.wait(80);
    expect(textIncludes(app, "欢迎使用 Forge")).toBe(false);
    // Can still be reopened from the top bar.
    await app.press("id:onboarding-open");
    await waitText(app, "欢迎使用 Forge");
    await app.press("id:onboarding-skip");
    await app.waitUntil(() => !textIncludes(app, "跳过引导"));
  });
});
