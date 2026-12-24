import { describe, expect, test } from "nsh/test";
import {
  DEFAULT_UI_SETTINGS,
  createForgeMock,
  openForge,
  textIncludes,
  waitText,
} from "../support/forgeMock";

const PROJECT = { id: "proj-1", name: "demo", root: "/tmp/demo-project", updatedAt: 1 };

function baseSettings(overrides: Record<string, unknown> = {}) {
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

  test("jumps from context links to the owning page and closes settings", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings() },
      routes: {
        "/context/index-stats": {
          hasProject: true, projectName: "demo", root: "/tmp/demo-project",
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
    await app.waitUntil(() => !app.shows("id:settings-close"));
    expect(mock.count("/skills")).toBeGreaterThanOrEqual(1);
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
    let settingsPatch: Record<string, unknown> = {};
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings() },
      routes: {
        "/settings": (body: Record<string, unknown>) => {
          settingsPatch = body;
          return { settings: baseSettings(settingsPatch), models: [], providers: [] };
        },
        "/approvals/overview": (body: Record<string, unknown>) => {
          const t = state.threads[0];
          if (body.clearAll) {
            state.threads = [];
          } else if (t && body.threadId === "t-1") {
            if (body.clearThread) {
              state.threads = [];
            } else {
              if (typeof body.removeCommand === "string") t.commandPrefixes = t.commandPrefixes.filter((x) => x !== body.removeCommand);
              if (typeof body.removeAction === "string") t.actions = t.actions.filter((x) => x !== body.removeAction);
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
    const servers: Record<string, unknown>[] = [
      { name: "fs", command: "npx", args: ["-y", "server-fs"], envKeys: ["API_KEY"], enabled: true, source: "global", file: "/tmp/mcp.json" },
      { name: "proj-mcp", command: "uvx", args: ["srv"], envKeys: [], enabled: false, source: "project", file: "/tmp/demo-project/.mcp.json" },
    ];
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings() },
      routes: {
        "/mcp/servers": { servers },
        "/mcp/toggle": (body: Record<string, unknown>) => {
          for (const s of servers) if (s.name === body.name) s.enabled = body.enabled;
          return { ok: true };
        },
        "/mcp/test": { ok: true, toolCount: 1, tools: ["echo"] },
        "/mcp/save": (body: Record<string, unknown>) => {
          servers.push({ ...body, envKeys: body.env ? Object.keys(body.env as Record<string, string>) : [], source: body.scope, enabled: body.enabled });
          return { ok: true };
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

  test("shows Context Mode stats and purges the current project index with confirmation", async () => {
    let purged = false;
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings({ contextMode: false }) },
      routes: {
        "/context/index-stats": (body: Record<string, unknown>) => {
          if (body.purge) purged = true;
          return {
            hasProject: true, projectName: "demo", root: "/tmp/demo-project",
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
    await app.waitUntil(() => purged && textIncludes(app, "当前项目索引"));
    await app.waitUntil(() => !app.shows("id:context-purge-confirm"));
  });
});

describe("Settings team defaults", () => {
  test("persists mission confirm mode and maxAgents immediately", async () => {
    const patches: Record<string, unknown>[] = [];
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: baseSettings() },
      routes: {
        "/settings": (body: Record<string, unknown>) => {
          patches.push(body);
          return { settings: baseSettings(body), models: [], providers: [] };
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
