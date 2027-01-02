import { describe, expect, test } from "nsh/test";
import type { ProjectOverview, QueryMetadata } from "../../src/api/generated";
import { createStateFixture } from "../support/stateFixture";
import { symbolMention } from "../../src/state/mentions";
import { createProjectSetup } from "../../src/state/project";
import { createForgeMock, openForge, projectOverview, textIncludes, waitText } from "../support/forgeMock";

const first = { id: "one", name: "One", root: "/tmp/one" };
const second = { id: "two", name: "Two", root: "/tmp/two" };
const bootstrap = { projects: [first, second], settings: { projectId: second.id } };
const deps = { selectProject: () => {}, refreshRunLists: async () => {} };

describe("Project initialization", () => {
  test("restores the saved project, keeps empty folders usable, and starts the selected folder once", async () => {
    const mock = createForgeMock({ bootstrap, routes: {
      "/pick_project": { path: first.root }, "/open_project": first,
    } });
    const app = await openForge(mock);
    await app.waitFor("id:project-describe");
    expect(mock.last("/project/prepare")?.body).toEqual({ projectId: second.id, action: "start" });
    expect(mock.count("/project/analyze")).toBe(0);
    await app.press("id:project-describe");
    expect(app.value("id:composer-input")).toBe("请帮我创建一个项目，需求是：");
    await app.press("id:project-collapse");
    await app.waitUntil(() => !app.shows("id:project-describe"));
    expect(mock.last("/project/prepare")?.body).toEqual({ projectId: second.id, collapsed: true });
    await app.press("id:composer-project-trigger");
    await app.waitFor("id:project-setup");
    await app.press("id:open-folder");
    await app.waitFor("id:project-describe");
    expect(mock.last("/project/prepare")?.body).toEqual({ projectId: first.id, action: "start" });
    expect(mock.count("/project/prepare")).toBe(3);
    await app.press("id:composer-project-trigger");
    await app.waitFor("id:open-folder");
    await app.press("id:open-folder");
    await app.waitUntil(() => mock.count("/bootstrap") === 3);
    expect(mock.count("/project/prepare")).toBe(4);
    expect(mock.last("/project/prepare")?.body).toEqual({ projectId: first.id, action: "start" });
  });

  test("project wakes refresh the graph without an active run, and a host restart refreshes its baseline", async () => {
    const version = { epoch: "A", project: 0, runs: 0, mission: 0, trace: 0 };
    let calls = 0;
    let starts = 0;
    const mock = createForgeMock({ bootstrap, routes: {
      "/project/prepare": () => projectOverview(second, { phase: ++starts === 1 ? "scanning" : "ready", generation: starts === 1 ? 9 : 1 }),
      "/project/status": () => projectOverview(second, { phase: starts > 1 ? "ready" : "scanning", generation: starts > 1 ? 1 : 9 }),
      "/sync/wait": () => {
        calls += 1;
        return { version: { ...version, project: calls, epoch: calls < 3 ? "A" : "B" }, timedOut: false };
      },
    } });
    const app = await openForge(mock);
    await waitText(app, "代码图已就绪");
    expect(starts).toBe(2);
    expect(mock.last("/sync/wait")?.body.project).toBe(true);
    expect(mock.count("/project/status") >= 2).toBe(true);
    expect(mock.count("/live")).toBe(0);
  });

  test("a first task can start while project preparation is still running", async () => {
    const data = projectOverview(second, { phase: "scanning", currentPath: "src/lib.rs" });
    const mock = createForgeMock({ bootstrap, routes: {
      "/project/prepare": data, "/project/status": data,
      "/run": { runId: "run", threadId: "thread", sessionId: "session" },
    } });
    const app = await openForge(mock);
    await waitText(app, "正在分析 src/lib.rs");
    await app.type("id:composer-input", "解释项目结构");
    await app.press("id:send-button");
    await app.waitUntil(() => mock.count("/run") === 1);
    expect(mock.last("/run")?.body.projectId).toBe(second.id);
    expect(mock.last("/run")?.body.workspace).toBe(second.root);
    expect(mock.last("/run")?.body.prompt).toBe("解释项目结构");
    expect(mock.count("/project/analyze")).toBe(0);
  });

  test("pause, resume, rebuild and provider changes stay scoped to the current project", async () => {
    const mock = createForgeMock({ bootstrap });
    const app = await openForge(mock);
    await app.waitFor("id:project-graph");
    await app.press("id:project-graph");
    await app.waitFor("id:project-rebuild");
    await app.press("id:project-rebuild");
    await waitText(app, "正在建立代码图");
    expect(mock.last("/project/prepare")?.body.action).toBe("rebuild");
    await app.press("id:project-close");
    await app.waitFor("id:project-pause");
    await app.press("id:project-pause");
    await app.waitFor("id:project-resume");
    expect(mock.last("/project/prepare")?.body.action).toBe("pause");
    await app.press("id:project-resume");
    await app.waitFor("id:project-pause");
    expect(mock.last("/project/prepare")?.body.action).toBe("resume");
    await app.press("id:project-graph");
    await app.waitFor("id:project-external");
    expect(app.shows("id:project-external-init")).toBe(false);
    await app.press("id:project-external");
    await app.waitFor("id:project-external-init");
    expect(mock.last("/project/prepare")?.body).toEqual({ projectId: second.id, provider: "external" });
    await app.press("id:project-external-init");
    await app.waitUntil(() => mock.last("/project/prepare")?.body.action === "externalInit");
  });

  test("environment checks show command provenance and AI drafts need a fresh preview before applying", async () => {
    const data = projectOverview(second, {
      phase: "ready", modules: [{ path: "ui", name: "desktop", markers: ["nsh.json"] }],
      commands: [{ program: "nsh", args: ["test"], cwd: "ui", source: "ui/nsh.json", available: false }],
      rules: [{ path: "AGENTS.md", preview: "已有规则" }],
    });
    const mock = createForgeMock({ bootstrap, routes: {
      "/project/prepare": ({ module }) => { if (module !== undefined) data.module = module; return data; },
      "/project/status": () => data,
      "/project/analyze": { projectId: second.id, revision: 1, content: "先运行检查", sources: ["ui/nsh.json"] },
      "/project/rules/preview": ({ content }) => ({ diff: "--- AGENTS.md\n+++ AGENTS.md\n@@ -1 +1,2 @@\n 已有规则\n+" + content + "\n", expectedHash: "seen" }),
      "/project/rules/apply": { ok: true },
      "/knowledge_add": ({ project_id, ...entry }) => ({ item: {
        ...entry, projectId: project_id, id: "saved", source: "ui", enabled: true,
        appliedCount: 0, lastAppliedAt: null, createdAt: 1, updatedAt: 1,
      } }),
    } });
    const app = await openForge(mock);
    await app.waitFor("id:project-commands");
    await app.press("id:project-commands");
    await waitText(app, "缺少工具 nsh");
    await waitText(app, "来源 ui/nsh.json");
    expect(mock.last("/project/prepare")?.body.action).toBe("check");
    expect(mock.count("/verify")).toBe(0);
    await app.press("id:project-tab-structure");
    await app.press("id:project-module-ui");
    await app.waitUntil(() => mock.last("/project/prepare")?.body.module === "ui");
    expect(mock.count("/project/analyze")).toBe(0);
    await app.press("id:project-analyze");
    await app.waitFor("id:project-draft");
    expect(app.value("id:project-draft")).toBe("先运行检查");
    await app.press("id:project-knowledge");
    await waitText(app, "已保存到项目知识");
    expect(mock.last("/knowledge_add")?.body.project_id).toBe(second.id);
    await app.press("id:project-preview");
    await app.waitFor("id:project-apply");
    expect(mock.count("/project/rules/apply")).toBe(0);
    await app.type("id:project-draft", "再运行测试");
    await app.waitUntil(() => !app.shows("id:project-apply"));
    await app.press("id:project-preview");
    await app.waitFor("id:project-apply");
    await app.press("id:project-apply");
    await waitText(app, "已写入 AGENTS.md");
    expect(mock.last("/project/rules/apply")?.body).toEqual({ ...mock.last("/project/rules/preview")?.body, expectedHash: "seen" });
  });

  test("missing folders only offer relocation and the same project ID activates its new root", async () => {
    const moved = { ...second, root: "/tmp/moved" };
    let relocated = false;
    const mock = createForgeMock({ bootstrap, routes: {
      "/project/prepare": () => relocated ? projectOverview(moved) : projectOverview(second, { phase: "unavailable" }),
      "/project/status": () => relocated ? projectOverview(moved) : projectOverview(second, { phase: "unavailable" }),
      "/pick_project": { path: moved.root },
      "/project/rebind": () => { relocated = true; return moved; },
    } });
    const app = await openForge(mock);
    await app.waitFor("id:project-relocate");
    await app.press("id:toggle-inspector");
    await app.waitFor("id:right-panel-task");
    await app.press("id:composer-project-trigger");
    await app.waitFor("id:project-setup");
    await app.press("id:project-setup");
    await app.waitFor("id:project-close");
    expect(app.shows("id:project-replace")).toBe(false);
    mock.set("/bootstrap", { projects: [first, moved], runs: [] });
    await app.press("id:project-relocate");
    await app.waitFor("id:project-describe");
    expect(mock.last("/project/rebind")?.body).toEqual({ projectId: second.id, path: moved.root, replacement: false });
    expect(mock.count("/project/prepare")).toBe(2);
    await app.waitUntil(() => mock.last("/project/tree")?.body.workspace === moved.root);
  });

  test("a replacement needs explicit confirmation and receives a distinct project ID", async () => {
    const replacement = { ...second, id: "replacement" };
    const missing = projectOverview(second, { phase: "unavailable", replaced: true, issues: ["项目目录已被替换"] });
    const mock = createForgeMock({ bootstrap, routes: {
      "/project/prepare": ({ projectId }) => projectId === second.id ? missing : projectOverview(replacement),
      "/project/status": () => projectOverview(replacement),
      "/project/rebind": replacement,
    } });
    const app = await openForge(mock);
    await app.waitFor("id:project-replace");
    const detached = { ...second, root: "forge:detached:" + second.id };
    mock.set("/bootstrap", { projects: [replacement, detached, first], runs: [] });
    await app.press("id:project-replace");
    await app.waitFor("id:project-replace-confirm");
    expect(mock.count("/project/rebind")).toBe(0);
    await app.press("id:project-replace-confirm");
    await app.waitFor("id:project-describe");
    expect(mock.last("/project/rebind")?.body).toEqual({ projectId: second.id, path: second.root, replacement: true });
    expect(mock.last("/project/prepare")?.body.projectId).toBe(replacement.id);
    await app.press("id:composer-project-trigger");
    await waitText(app, "原目录已解绑");
    mock.set("/project/prepare", projectOverview(detached, { phase: "unavailable" }));
    await app.press("id:project-select-two");
    await app.waitFor("id:project-relocate");
    expect(mock.last("/project/prepare")?.body.projectId).toBe(second.id);
    expect(app.shows("id:project-replace")).toBe(false);
  });

  test("late A → B → A responses cannot overwrite a reopened workspace or its editable draft", async () => {
    const { core } = createStateFixture();
    const pending: ((data: ProjectOverview) => void)[] = [];
    const mock = createForgeMock({ routes: {
      "/project/prepare": () => new Promise<ProjectOverview>((resolve) => pending.push(resolve)),
      "/project/status": () => projectOverview(first, { generation: 10, configDraft: "incoming" }),
    } });
    const s = createProjectSetup(core, deps, mock.api);
    core.project.set(first);
    const a = s.activateProjectOverview(first);
    core.project.set(second);
    const b = s.activateProjectOverview(second);
    core.project.set(first);
    const current = s.activateProjectOverview(first);
    s.activateProjectOverview(first);
    expect(pending.length).toBe(3);
    pending[2](projectOverview(first, { generation: 3, configDraft: "current" }));
    await current;
    pending[0](projectOverview(first, { generation: 99, configDraft: "old" }));
    pending[1](projectOverview(second));
    await Promise.all([a, b]);
    expect(s.configDraft()).toBe("current");
    s.editProjectDraft(".agent/project.toml", "edited");
    await s.syncProject(true);
    expect(s.projectOverview()?.generation).toBe(10);
    expect(s.configDraft()).toBe("edited");
  });

  test("failed configuration writes keep the draft and require another preview", async () => {
    const { core } = createStateFixture();
    core.project.set(second);
    const mock = createForgeMock({ bootstrap, routes: {
      "/project/rules/preview": { diff: "changed", expectedHash: "previous" },
      "/project/rules/apply": () => { throw new Error("规则已改变"); },
    } });
    const s = createProjectSetup(core, deps, mock.api);
    await s.activateProjectOverview(second);
    s.editProjectDraft(".agent/project.toml", "commands = []");
    await s.previewProjectRule(".agent/project.toml");
    await s.applyProjectRule();
    expect(s.rulePreview()).toBe(null);
    expect(s.projectFeedback()).toContain("规则已改变");
    expect(s.configDraft()).toBe("commands = []");
    await s.applyProjectRule();
    expect(mock.count("/project/rules/apply")).toBe(1);
  });

  test("the open graph refreshes on publication or provider changes, ignoring scan progress", async () => {
    const data = projectOverview(second, { phase: "scanning", revision: 4 });
    const version = { epoch: "host", project: 0, runs: 0, mission: 0, trace: 0 };
    const metadata = (): QueryMetadata => ({ graph_revision: data.revision, source_snapshot: null,
      providers: [data.activeProvider], freshness: "current", incomplete_reasons: [] });
    const mock = createForgeMock({ bootstrap, routes: {
      "/sync/wait": () => ({ version: { ...version, project: ++version.project }, timedOut: false }),
      "/project/prepare": data,
      "/project/status": () => ({ ...data, updatedAt: ++data.updatedAt, files: ++data.files }),
      "/graph/map": () => ({
        metadata: metadata(), scope: "", unresolved_imports: 0, truncated: false, edges: [],
        nodes: [{
          id: `map-${data.activeProvider}-${data.revision}`, kind: "module" as const,
          label: `${data.activeProvider}:${data.revision}`, path: "src", summary: null, summary_source: null,
          layer: 0, file_count: 2, test_file_count: 0, cyclic: false, top_files: [], external_deps: [], commands: [],
        }],
      }),
      "/graph/search": () => ({ metadata: metadata(), symbols: [], truncated: false }),
    } });
    const app = await openForge(mock);
    await app.press("id:nav-graph");
    await app.waitFor("id:code-map-node-map-builtin-4");
    await app.press("id:code-map-node-map-builtin-4");
    await app.waitFor("id:code-map-discuss");
    const statusReads = mock.count("/project/status");
    await app.waitUntil(() => mock.count("/project/status") >= statusReads + 2);
    expect(mock.count("/graph/map")).toBe(1);
    expect(mock.count("/graph/search")).toBe(0);
    data.phase = "ready";
    data.revision = 5;
    await app.waitFor("id:code-map-node-map-builtin-5");
    expect(app.shows("id:code-map-node-map-builtin-4")).toBe(false);
    data.activeProvider = "external";
    await app.waitFor("id:code-map-node-map-external-5");
    expect(mock.count("/graph/map")).toBe(3);
    expect(mock.count("/graph/search")).toBe(0);
  });

  test("definition, impact and mention use the selected path and line for duplicate names", async () => {
    const metadata: QueryMetadata = { graph_revision: 4, source_snapshot: null, providers: ["builtin"], freshness: "current", incomplete_reasons: [] };
    const symbols = ["one.rs", "two.rs"].map((path) => ({
      path, name: "new", line: 2, end_line: 4, kind: "function", signature: "fn new()", stable_key: path + "::new",
    }));
    const symbol = symbols[1];
    const mock = createForgeMock({ bootstrap, routes: {
      "/graph/map": {
        metadata, scope: "", unresolved_imports: 0, truncated: false, edges: [],
        nodes: [{
          id: "mod-one", kind: "module" as const, label: "Module One", path: "src", summary: null,
          summary_source: null, layer: 0, file_count: 2, test_file_count: 0, cyclic: false,
          top_files: [], external_deps: [], commands: [],
        }],
      },
      "/graph/search": { metadata, symbols, truncated: false },
      "/graph/context": { context: { metadata: { ...metadata, graph_revision: 5 }, symbols_not_found: [], truncated: false,
        results: [{ symbol, signature: symbol.signature, freshness: "current" }] } },
      "/graph/impact": { report: { symbol, affected_files: [], total_files: 0, tests: [], truncated: false, freshness: "current" } },
    } });
    const app = await openForge(mock);
    await app.press("id:nav-graph");
    await app.waitFor("id:code-map-node-mod-one");
    await app.type("id:graph-search", "new");
    await app.waitFor("id:code-map-search-symbol-1");
    await app.press("id:code-map-search-symbol-1");
    await app.waitFor("id:graph-tab-context");
    expect(mock.last("/graph/context")?.body.selection).toEqual(symbol);
    expect(mock.last("/graph/context")?.body.project_id).toBe(second.id);
    expect(mock.last("/graph/context")?.body.revision).toBe(4);
    await app.press("id:graph-tab-impact");
    await app.waitUntil(() => mock.count("/graph/impact") === 1);
    expect(mock.last("/graph/impact")?.body.selection).toEqual(symbol);
    expect(mock.last("/graph/impact")?.body.revision).toBe(5);
    expect(symbolMention({ ...symbol, path: "src one/two.rs" })).toBe("src%20one/two.rs:2#new");
  });
});

describe("Project environment inline verification", () => {
  const readyData = () =>
    projectOverview(second, {
      phase: "ready",
      commands: [{ program: "cargo", args: ["test"], cwd: ".", source: "Cargo.toml", available: true }],
    });

  test("EV-1 runs L2 in place inside the dev environment panel and renders the result card inline", async () => {
    const data = readyData();
    const mock = createForgeMock({
      bootstrap,
      routes: {
        "/project/prepare": () => data,
        "/project/status": () => data,
        "/verify": () => ({
          ok: true,
          level: "L2",
          result: {
            outcome: "passed",
            duration_ms: 120,
            checks: [{ check_id: "cargo test", kind: "test", outcome: "passed", duration_ms: 120 }],
            missing_checks: [],
          },
        }),
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:project-commands", { timeout: 3000 });
    await app.press("id:project-commands");
    await app.waitFor("id:project-verify", { timeout: 2000 });
    expect(mock.count("/verify")).toBe(0);

    await app.press("id:project-verify");
    await app.waitFor("id:project-verify", { timeout: 1500 });
    await app.waitUntil(() => textIncludes(app, "cargo test") && textIncludes(app, "L2 验证通过"), { timeout: 2500 });
    expect(mock.count("/verify")).toBe(1);
    expect(mock.last("/verify")?.body.level).toBe("L2");
    expect(mock.last("/verify")?.body.run_id).toBe("");
    expect(mock.last("/verify")?.body.projectId).toBe(second.id);
    expect(app.shows("id:project-verify")).toBe(true);
  });

  test("EV-2 keeps verification errors inline and retryable without touching project init recovery state", async () => {
    const data = readyData();
    let calls = 0;
    const mock = createForgeMock({
      bootstrap,
      routes: {
        "/project/prepare": () => data,
        "/project/status": () => data,
        "/verify": () => {
          calls += 1;
          throw new Error("mock verify boom");
        },
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:project-commands", { timeout: 3000 });
    await app.press("id:project-commands");
    await app.waitFor("id:project-verify", { timeout: 2000 });

    await app.press("id:project-verify");
    await waitText(app, "mock verify boom");
    await app.wait(200);
    expect(textIncludes(app, "mock verify boom")).toBe(true);

    // Button is re-enabled (press succeeds again), proving envVerifyBusy was reset.
    await app.press("id:project-verify");
    await app.waitUntil(() => calls === 2, { timeout: 2000 });
    expect(app.shows("id:project-retry")).toBe(false);
  });
});
