import type { RequestBody } from "../../src/api";
import type { McpServerInfo, UiSettings } from "../../src/types";
import { describe, expect, test } from "nsh/test";
import {
  DEFAULT_UI_SETTINGS, EMPTY_CATALOG,
  createForgeMock,
  openForge,
  textIncludes,
  waitText,
} from "../support/forgeMock";

const PROJECT = { id: "proj-1", name: "demo", root: "/tmp/demo-project", updatedAt: 1 };

function baseSettings(overrides: Partial<UiSettings> = {}): UiSettings {
  return { ...DEFAULT_UI_SETTINGS, ...overrides };
}

describe("Settings navigation and keyboard", () => {
  test("filters left navigation by search and clears dialog via Esc and opens via mod+,", async () => {
    const mock = createForgeMock({ bootstrap: { projects: [PROJECT], settings: baseSettings() } });
    const app = await openForge(mock, { platform: "macos" });
    await waitText(app, "今天想让 Forge 做什么？");
    expect(app.shows("id:settings-close")).toBe(false);

    await app.keyboard.press("mod+,");
    await app.waitUntil(() => app.shows("id:settings-close"));

    await app.type("id:settings-search", "沙箱");
    await app.waitUntil(() => app.shows("id:settings-tab-permissions"));
    expect(app.shows("id:settings-tab-models")).toBe(false);
    await app.press("id:settings-tab-permissions");
    await waitText(app, "默认审批策略");

    await app.keyboard.press("escape");
    await app.waitUntil(() => !app.shows("id:settings-close"));
  });

  test("jumps from context links to sibling settings sections without closing the dialog", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings() },
      routes: {
        "/context/index-stats": {
          ok: true, hasProject: true, projectName: "demo", root: "/tmp/demo-project",
          sourceCount: 2, chunkCount: 5, indexedBytes: 1000, returnedBytes: 200,
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.press("id:settings-tab-context");
    await waitText(app, "相关配置入口");
    await app.press("id:context-goto-skills");
    await app.waitFor("id:skill-save");
    expect(app.shows("id:settings-close")).toBe(true);
    await app.waitUntil(() => mock.count("/skills") >= 1);

    await app.press("id:settings-tab-context");
    await waitText(app, "相关配置入口");
    await app.press("id:context-goto-knowledge");
    await app.waitFor("id:knowledge-add");
    expect(app.shows("id:settings-close")).toBe(true);
  });
});

describe("Settings permissions and safety", () => {
  test("saves default approval policy immediately and manages remembered rules across threads", async () => {
    const state: {
      threads: { threadId: string; title: string; project: string; commandPrefixes: string[]; actions: string[]; count: number }[];
      totalRules: number;
    } = {
      threads: [
        {
          threadId: "t-1",
          title: "修复登录 bug",
          project: "demo",
          commandPrefixes: ["cargo test", "git status"],
          actions: ["edit_file:src/lib.rs"],
          count: 3,
        },
      ],
      totalRules: 3,
    };
    let settingsPatch: RequestBody<"/settings"> = {};
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings() },
      routes: {
        "/settings": (body) => {
          settingsPatch = body;
          return { ...EMPTY_CATALOG, settings: baseSettings(settingsPatch) };
        },
        "/approvals/overview": (body) => {
          const t = state.threads[0];
          if ("clearAll" in body && body.clearAll) {
            state.threads = [];
          } else if (t && "threadId" in body && body.threadId === "t-1") {
            if ("clearThread" in body && body.clearThread) {
              state.threads = [];
            } else {
              if ("removeCommand" in body) t.commandPrefixes = t.commandPrefixes.filter((x) => x !== body.removeCommand);
              if ("removeAction" in body) t.actions = t.actions.filter((x) => x !== body.removeAction);
              t.count = t.commandPrefixes.length + t.actions.length;
              if (t.count === 0) state.threads = [];
            }
          }
          const totalRules = state.threads.reduce((n, x) => n + x.count, 0);
          return { threads: state.threads, totalRules };
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.press("id:settings-tab-permissions");
    await app.waitUntil(() => textIncludes(app, "cargo test"));

    await app.press("id:settings-default-policy-ask");
    await app.waitUntil(() => settingsPatch.defaultApprovalPolicy === "ask");
    expect(settingsPatch.contextMode).toBeUndefined();

    await app.press("id:approval-rule-remove-t-1-0");
    await app.waitUntil(() => !textIncludes(app, "$ cargo test"));
    expect(textIncludes(app, "git status")).toBe(true);

    await app.press("id:approval-clear-all-open");
    await app.press("id:approval-clear-all-confirm");
    await app.waitUntil(() => textIncludes(app, "还没有记住的规则"));
  });
});

describe("Settings MCP and context sections", () => {
  test("toggles, tests and adds MCP servers without exposing env secret values", async () => {
    const servers: McpServerInfo[] = [
      { name: "fs", command: "npx", args: ["-y", "server-fs"], envKeys: ["API_KEY"], enabled: true, source: "global", file: "/tmp/mcp.json" },
      { name: "proj-mcp", command: "uvx", args: ["srv"], envKeys: [], enabled: false, source: "project", file: "/tmp/demo-project/.mcp.json" },
    ];
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings() },
      routes: {
        "/mcp/servers": { servers },
        "/mcp/toggle": (body) => {
          for (const s of servers) if (s.name === body.name) s.enabled = body.enabled;
          return { ok: true };
        },
        "/mcp/test": { ok: true, toolCount: 1, tools: ["echo"] },
        "/mcp/save": (body) => {
          servers.push({ ...body, envKeys: body.env ? Object.keys(body.env) : [], source: body.scope, enabled: body.enabled });
          return { ok: true, file: "/tmp/mcp.json" };
        },
      },
    });
    mock.set("/mcp/servers", () => ({ servers }));
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.press("id:settings-tab-mcp");
    await app.waitUntil(() => textIncludes(app, "API_KEY"));

    expect(textIncludes(app, "API_KEY")).toBe(true);
    expect(textIncludes(app, "sk-secret")).toBe(false);

    await app.press("id:mcp-toggle-fs");
    await app.waitUntil(() => mock.count("/mcp/toggle") >= 1);
    expect(mock.last("/mcp/toggle")!.body).toEqual({ name: "fs", scope: "global", enabled: false });
    await app.waitUntil(() => textIncludes(app, "已停用"));

    await app.press("id:mcp-test-fs");
    await app.waitUntil(() => textIncludes(app, "连接成功"));
    expect(mock.last("/mcp/test")!.body).toEqual({ name: "fs", scope: "global" });
    expect(textIncludes(app, "echo")).toBe(true);

    await app.press("id:mcp-test-proj-mcp");
    await app.waitFor("id:mcp-test-result-proj-mcp");
    expect(mock.last("/mcp/test")!.body).toEqual({ name: "proj-mcp", scope: "project", workspace: PROJECT.root });

    await app.press("id:mcp-add");
    await app.waitUntil(() => app.shows("id:mcp-form-save"));
    await app.press("id:mcp-form-save");
    await waitText(app, "请填写服务器名称");
    expect(mock.count("/mcp/save")).toBe(0);

    await app.type("id:mcp-name", "browser");
    await app.type("id:mcp-command", "npx");
    await app.type("id:mcp-args", "-y\nbrowser-mcp");
    await app.press("id:mcp-form-save");
    await app.waitUntil(() => mock.count("/mcp/save") === 1);
    const saved = mock.last("/mcp/save")!.body;
    expect(saved.name).toBe("browser");
    expect(saved.args).toEqual(["-y", "browser-mcp"]);
    await app.waitUntil(() => textIncludes(app, "browser") && app.shows("id:mcp-add"));
  });

  test("a stale project MCP entry is never tested without its workspace", async () => {
    const mock = createForgeMock({ routes: {
      "/mcp/servers": { servers: [{ name: "stale", source: "project", command: "uvx", args: [] }] },
    } });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:sidebar-mcp");
    await app.waitFor("id:mcp-test-stale");
    await app.press("id:mcp-test-stale");
    await waitText(app, "请先打开项目");
    expect(mock.count("/mcp/test")).toBe(0);
  });

  test("imports MCP JSON and tests an unsaved draft before saving", async () => {
    const servers: McpServerInfo[] = [];
    const importedBodies: RequestBody<"/mcp/import">[] = [];
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings() },
      routes: {
        "/mcp/servers": () => ({ servers }),
        "/mcp/test": (body) => {
          if ("command" in body && body.command) return { ok: true, toolCount: 2, tools: ["search", "read_page"] };
          return { ok: true, toolCount: 1, tools: ["echo"] };
        },
        "/mcp/save": (body) => {
          servers.push({ ...body, envKeys: [], source: body.scope });
          return { ok: true, file: "/tmp/mcp.json" };
        },
        "/mcp/import": (body) => {
          importedBodies.push(body);
          servers.push({ name: "srv-a", command: "uvx", args: ["srv-a"], envKeys: [], enabled: true, source: "global", file: "/tmp/mcp.json" });
          return { ok: true, imported: ["srv-a"], skipped: ["fs"] };
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");

    // Sidebar MCP shortcut jumps straight into Settings -> MCP.
    await app.press("id:sidebar-mcp");
    await app.waitFor("id:mcp-import-open");
    await app.waitFor("id:settings-tab-mcp");

    // Import flow: invalid url-only remote config is rejected client-side without calling the backend.
    await app.press("id:mcp-import-open");
    await app.waitFor("id:mcp-import-json");
    await app.type("id:mcp-import-json", '{"mcpServers":{"remote":{"url":"https://mcp.example.com"}}}');
    await app.press("id:mcp-import-submit");
    await waitText(app, "当前仅支持 stdio");
    expect(importedBodies.length).toBe(0);

    await app.clear("id:mcp-import-json");
    await app.type(
      "id:mcp-import-json",
      '{"mcpServers":{"srv-a":{"command":"uvx","args":["srv-a"]},"fs":{"command":"npx"}}}',
    );
    await waitText(app, "解析到 2 个服务器");
    await app.press("id:mcp-import-submit");
    await app.waitUntil(() => importedBodies.length === 1);
    expect(importedBodies[0].scope).toBe("global");
    expect(importedBodies[0].overwrite).toBe(false);
    await waitText(app, "已导入 1 个服务器");
    await app.waitFor("id:mcp-import-open");

    // Draft test in the add form calls /mcp/test with command args and never saves implicitly.
    await app.press("id:mcp-add");
    await app.waitFor("id:mcp-form-test");
    await app.type("id:mcp-name", "draft-srv");
    await app.type("id:mcp-command", "npx");
    await app.press("id:mcp-form-test");
    await app.waitFor("id:mcp-draft-test-result");
    await waitText(app, "连接成功 · 2 个工具");
    expect(textIncludes(app, "read_page")).toBe(true);
    expect(mock.count("/mcp/save")).toBe(0);

    await app.press("id:mcp-form-save");
    await app.waitUntil(() => mock.count("/mcp/save") === 1);
  });

  test("shows Context Mode stats and purges the current project index with confirmation", async () => {
    let purged = false;
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings({ contextMode: false }) },
      routes: {
        "/context/index-stats": (body) => {
          if (body.purge) purged = true;
          return {
            ok: true, hasProject: true, projectName: "demo", root: "/tmp/demo-project",
            sourceCount: purged ? 0 : 24, chunkCount: purged ? 0 : 312,
            indexedBytes: purged ? 0 : 1_800_000, returnedBytes: purged ? 0 : 280_000,
          };
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.press("id:settings-tab-context");
    await app.waitUntil(() => textIncludes(app, "312"));

    await app.press("id:context-purge-index");
    await app.press("id:context-purge-confirm");
    await app.waitUntil(() => purged && textIncludes(app, "当前项目的 Context Mode 索引"));
    await app.waitUntil(() => !app.shows("id:context-purge-confirm"));
  });
});

describe("Settings team defaults", () => {
  test("persists mission confirm mode and maxAgents immediately", async () => {
    const patches: RequestBody<"/settings">[] = [];
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings() },
      routes: {
        "/settings": (body) => {
          patches.push(body);
          return { ...EMPTY_CATALOG, settings: baseSettings(body) };
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.press("id:settings-tab-team");
    await waitText(app, "默认最大并行 Agent 数");

    await app.press("id:settings-mission-mode-auto");
    await app.waitUntil(() => patches.some((p) => p.missionConfirmMode === "auto"));
    await app.press("id:settings-max-agents-4");
    await app.waitUntil(() => patches.some((p) => p.defaultMaxAgents === 4));
  });
});

describe("Settings model search and filtering", () => {
  const MODELS = [
    { provider: "magpie", id: "mistral/deepseek-v4-flash", name: "DeepSeek V4 Flash" },
    { provider: "magpie", id: "mistral/deepseek-v4-pro", name: "DeepSeek V4 Pro" },
    { provider: "magpie", id: "mistral/other-model", name: "Other Model" },
    { provider: "magpie", id: "kimi-k3", name: "Kimi K3" },
    { provider: "arena", id: "arena-gpt", name: "Arena GPT" },
    { provider: "arena", id: "arena-claude", name: "Arena Claude" },
  ];
  const PROVIDERS = [
    { id: "magpie", name: "magpie", baseUrl: "http://127.0.0.1:3425/v1", configured: true, modelCount: 4 },
    { id: "arena", name: "Arena", baseUrl: "https://arena.example.com/v1", configured: true, modelCount: 2 },
  ];

  function makeModelMock(initialModel = "magpie::mistral/other-model", failSaves = false) {
    const state: { model: string; failSaves: boolean } = { model: initialModel, failSaves };
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings({ model: initialModel }), models: MODELS, providers: PROVIDERS },
      routes: {
        "/settings": (body) => {
          if (state.failSaves) throw new Error("disk full");
          const next = { ...baseSettings(state.model ? { model: state.model } : {}), ...body };
          state.model = String(next.model);
          return { ...EMPTY_CATALOG, settings: baseSettings({ model: state.model }), models: MODELS, providers: PROVIDERS };
        },
      },
    });
    return { mock, state };
  }

  test("filters current provider models by multi-token, sets default in place, rolls back on error and resets on provider switch", async () => {
    const { mock, state } = makeModelMock();
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.press("id:settings-tab-models");
    await app.waitFor("id:provider-model-filter");
    await app.waitFor("id:provider-model-use-mistral/deepseek-v4-flash");

    // Multi-token filter narrows the 4 models down to 1 and hides non-matching Auto row.
    await app.type("id:provider-model-filter", "DeepSeek v4 flash");
    await app.waitUntil(() => !app.shows("id:provider-model-use-mistral/deepseek-v4-pro"));
    expect(app.shows("id:provider-model-use-mistral/deepseek-v4-flash")).toBe(true);
    expect(app.shows("id:provider-model-use-mistral/other-model")).toBe(false);
    expect(app.shows("id:provider-model-use-auto")).toBe(false);
    expect(textIncludes(app, "匹配 1 / 4 个模型")).toBe(true);

    // Clicking the model row sets it as default model immediately without closing dialog.
    await app.press("id:provider-model-use-mistral/deepseek-v4-flash");
    await app.waitUntil(() => state.model === "magpie::mistral/deepseek-v4-flash");
    await waitText(app, "已设为默认模型：magpie/mistral/deepseek-v4-flash");
    expect(app.shows("id:settings-close")).toBe(true);

    // Empty filter result shows reset action.
    await app.type("id:provider-model-filter", "zzzz-none");
    await app.waitFor("id:provider-model-filter-reset");
    expect(textIncludes(app, "没有匹配「DeepSeek v4 flashzzzz-none」的模型")).toBe(true);
    await app.press("id:provider-model-filter-reset");
    await app.waitFor("id:provider-model-use-mistral/other-model");

    // Rollback on failure keeps previous default model selected.
    state.failSaves = true;
    await app.press("id:provider-model-use-kimi-k3");
    await app.waitFor("id:settings-save-error");
    expect(state.model).toBe("magpie::mistral/deepseek-v4-flash");
    expect(textIncludes(app, "已设为默认模型：magpie/kimi-k3")).toBe(false);
    state.failSaves = false;

    // Switching provider clears the model filter; provider filter narrows left list and updates detail.
    await app.type("id:provider-model-filter", "no-such-model-xyz");
    await app.waitFor("id:provider-model-filter-reset");
    await app.type("id:provider-filter", "arena");
    await app.waitUntil(() => !app.shows("id:provider-row-magpie"));
    expect(app.shows("id:provider-row-arena")).toBe(true);
    await app.waitFor("id:provider-model-use-arena-gpt");
    expect(app.shows("id:provider-model-use-mistral/other-model")).toBe(false);

    // Typing unmatched provider query shows provider empty state with reset.
    await app.type("id:provider-filter", "qqq-none");
    await app.waitFor("id:provider-filter-reset");
    expect(textIncludes(app, "没有匹配的供应商")).toBe(true);
    await app.press("id:provider-filter-reset");
    await app.waitFor("id:provider-row-magpie");
  });

  test("default model dropdown offers native search and provider groups", async () => {
    const { mock, state } = makeModelMock("auto");
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.press("id:settings-tab-models");
    await app.press("id:settings-default-model");
    await app.waitFor("id:settings-default-model-search");
    await app.waitFor("text:magpie/mistral/deepseek-v4-flash");

    // Typing in search filters down to arena/arena-gpt only.
    await app.type("id:settings-default-model-search", "arena-gpt");
    await app.waitUntil(() => !textIncludes(app, "magpie/mistral/deepseek-v4-flash"));
    expect(textIncludes(app, "arena/arena-gpt")).toBe(true);
    await app.press("text:arena/arena-gpt");
    await app.waitUntil(() => state.model === "arena::arena-gpt");
    expect(app.shows("id:settings-close")).toBe(true);

    // Reopening and typing a non-matching query shows the empty message, Esc closes popup without closing dialog.
    await app.press("id:settings-default-model");
    await app.waitFor("id:settings-default-model-search");
    await app.type("id:settings-default-model-search", "zzzz-does-not-exist");
    await waitText(app, "没有匹配的选项");
    await app.keyboard.press("escape");
    await app.waitUntil(() => !app.shows("id:settings-default-model-search"));
    expect(app.shows("id:settings-close")).toBe(true);
  });

  test("auto query counts only provider models and zero-model provider shows hint", async () => {
    const providersWithEmpty = [...PROVIDERS, { id: "empty-prov", name: "EmptyProv", baseUrl: "https://e.example.com", configured: true, modelCount: 0 }];
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings({ model: "auto" }), models: MODELS, providers: providersWithEmpty },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.press("id:settings-tab-models");
    await app.waitFor("id:provider-model-filter");

    await app.type("id:provider-model-filter", "auto");
    await app.waitFor("id:provider-model-use-auto");
    expect(textIncludes(app, "匹配 0 / 4 个模型")).toBe(true);
    expect(app.shows("id:provider-model-use-mistral/deepseek-v4-flash")).toBe(false);
    expect(textIncludes(app, "没有匹配")).toBe(false);

    // Switch to zero-model provider via provider filter: hint shows and model filter doesn't collide.
    await app.press("id:provider-model-filter-clear");
    await app.type("id:provider-filter", "emptyprov");
    await app.waitFor("id:provider-models-empty-hint");
    expect(textIncludes(app, "该供应商暂无模型，点击上方「编辑」添加。")).toBe(true);
    expect(app.shows("id:provider-model-filter-reset")).toBe(false);
  });
});
