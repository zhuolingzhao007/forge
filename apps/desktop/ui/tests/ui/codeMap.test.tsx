import { describe, expect, test, type App } from "nsh/test";
import type {
  CodeMapEdge,
  CodeMapNode,
  CodeMapResponse,
  CodeMapSummaryRequest,
  QueryMetadata,
  SymbolInfo,
} from "../../src/api/generated";
import { fileMention } from "../../src/state/mentions";
import {
  createForgeMock,
  openForge,
  projectOverview,
  textIncludes,
  type MockRoutes,
} from "../support/forgeMock";

const first = { id: "one", name: "Alpha", root: "/tmp/alpha" };
const second = { id: "two", name: "Beta", root: "/tmp/beta" };

const NOTE = "内置代码图按标识符推断引用。遇到同名定义时，请按文件路径和行号核对调用关系。";

function meta(providers: string[] = ["local"], graphRevision = 1): QueryMetadata {
  return {
    source_snapshot: null,
    graph_revision: graphRevision,
    providers,
    freshness: "current",
    incomplete_reasons: [],
  };
}

function sym(path: string, line: number, name: string): SymbolInfo {
  return {
    name,
    kind: "function",
    path,
    line,
    end_line: line + 2,
    signature: `fn ${name}()`,
    stable_key: `${path}::${name}`,
  };
}

function mapNode(id: string, overrides: Partial<CodeMapNode> = {}): CodeMapNode {
  return {
    kind: "module",
    label: id,
    summary: null,
    summary_source: null,
    layer: 0,
    file_count: 3,
    test_file_count: 0,
    cyclic: false,
    top_files: [],
    external_deps: [],
    commands: [],
    ...overrides,
    id,
    path: overrides.path ?? id,
  };
}

function mapEdge(from: string, to: string, kind: CodeMapEdge["kind"] = "import"): CodeMapEdge {
  return { from, to, kind, weight: 1 };
}

function mapResp(nodes: CodeMapNode[], overrides: Partial<CodeMapResponse> = {}): CodeMapResponse {
  return {
    metadata: meta(),
    scope: "",
    nodes,
    edges: [],
    unresolved_imports: 0,
    truncated: false,
    ...overrides,
  };
}

function emptyShellRoutes(): MockRoutes {
  return {
    "/observability": {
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
    },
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

function baseRoutes(overrides: MockRoutes = {}): MockRoutes {
  return {
    ...emptyShellRoutes(),
    "/mentions": { query: "", files: [], symbols: [] },
    "/pick_project": { path: null },
    "/open_project": first,
    "/graph/map": mapResp([]),
    "/graph/search": { metadata: meta(), symbols: [], truncated: false },
    "/graph/context": (body) => {
      const selected = body.selection ?? sym("src/default.rs", 1, "fallbackSymbol");
      return {
        context: {
          metadata: meta(),
          symbols_not_found: [],
          truncated: false,
          results: [{ symbol: selected, signature: selected.signature, freshness: "current" }],
        },
      };
    },
    "/graph/impact": (body) => {
      const selected = body.selection ?? sym("src/default.rs", 1, "fallbackSymbol");
      return {
        report: {
          symbol: selected,
          affected_files: [],
          total_files: 0,
          tests: [],
          truncated: false,
          freshness: "current",
        },
      };
    },
    "/graph/file-symbols": (body) => ({ metadata: meta(), path: body.path, symbols: [] }),
    "/graph/map/summarize": { graph_revision: 1, summaries: [] },
    "/file/content": { content: "line1\nline2\nline3", binary: false, truncated: false },
    ...overrides,
  };
}

async function openCodeMap(routes: MockRoutes = {}, projects = [first]) {
  const mock = createForgeMock({
    bootstrap: { projects, settings: { projectId: projects[0].id } },
    routes: baseRoutes(routes),
  });
  const app = await openForge(mock);
  await app.press("id:nav-graph");
  await app.waitUntil(() => textIncludes(app, "代码地图"));
  return { mock, app };
}

async function openSymbolViaSearch(app: App) {
  await app.type("id:graph-search", "dup");
  await app.waitFor("id:code-map-search-symbol-0");
  await app.press("id:code-map-search-symbol-0");
  await app.waitFor("id:graph-tab-context");
}

describe("Code Map acceptance scenarios", () => {
  test("AC-01 opening code map shows module cards and hides default symbol list and search dropdown", async () => {
    const listedSymbol = sym("src/should-not-list.ts", 5, "DefaultListedSymbolXYZ");
    const { app } = await openCodeMap({
      "/graph/map": mapResp(
        [
          mapNode("mod-a", { label: "Alpha Module" }),
          mapNode("mod-b", { label: "Beta Module", layer: 1 }),
        ],
        { edges: [mapEdge("mod-a", "mod-b")] },
      ),
      "/graph/search": { metadata: meta(), symbols: [listedSymbol], truncated: false },
    });

    await app.waitFor("id:code-map-node-mod-a");
    await app.waitFor("id:code-map-node-mod-b");
    expect(textIncludes(app, "Alpha Module")).toBe(true);
    expect(textIncludes(app, "Beta Module")).toBe(true);
    expect(textIncludes(app, "DefaultListedSymbolXYZ")).toBe(false);
    expect(app.shows("id:code-map-search-results")).toBe(false);
    expect(app.shows("id:graph-tab-context")).toBe(false);
  });

  test("AC-02 selecting module B shows summary, upstream, downstream, commands and top files", async () => {
    const { app } = await openCodeMap({
      "/graph/map": mapResp(
        [
          mapNode("mod-a", { label: "Module A", summary: "A inspector summary" }),
          mapNode("mod-b", {
            label: "Module B",
            summary: "B inspector summary",
            summary_source: "readme",
            top_files: ["pkg/b/main.rs"],
            commands: [
              { program: "cargo", args: ["test"], cwd: "pkg/b", source: "pkg/b/Cargo.toml", available: true },
            ],
          }),
          mapNode("mod-c", { label: "Module C", summary: "C inspector summary" }),
        ],
        { edges: [mapEdge("mod-a", "mod-b"), mapEdge("mod-b", "mod-c")] },
      ),
    });
    await app.waitFor("id:code-map-node-mod-b");
    await app.press("id:code-map-node-mod-b");
    await app.waitFor("id:code-map-upstream-mod-a");

    expect(app.shows("id:code-map-downstream-mod-c")).toBe(true);
    expect(app.shows("id:code-map-top-file-0")).toBe(true);
    expect(app.shows("id:code-map-upstream-mod-c")).toBe(false);
    const inspectorText = () => app.texts("id:code-map-inspector").join(" ");
    expect(inspectorText()).toContain("B inspector summary");
    expect(inspectorText()).toContain("cargo");

    await app.press("id:code-map-upstream-mod-a");
    await app.waitUntil(() => inspectorText().includes("A inspector summary"));
    expect(inspectorText()).toContain("A inspector summary");
  });

  test("AC-03 drill-down requests scope, renders internal and external entries, breadcrumb resets scope", async () => {
    const { mock, app } = await openCodeMap({
      "/graph/map": (body) => {
        if (body.scope === "packages/a") {
          return mapResp(
            [
              mapNode("packages/a/src", {
                kind: "group",
                label: "src",
                path: "packages/a/src",
                external_deps: [{ node_id: "ext-lib", label: "ExternalDepLabelXYZ", direction: "out", count: 2 }],
              }),
              mapNode("packages/a/index.ts", { kind: "file", label: "index.ts", path: "packages/a/index.ts" }),
            ],
            { scope: "packages/a" },
          );
        }
        return mapResp([mapNode("mod-a", { path: "packages/a", label: "Pkg A" })]);
      },
    });
    await app.waitFor("id:code-map-node-mod-a");
    await app.press("id:code-map-drill-mod-a");
    await app.waitFor("id:code-map-node-packages/a/src");
    await app.waitFor("id:code-map-node-packages/a/index.ts");
    expect(mock.last("/graph/map")?.body.scope).toBe("packages/a");
    expect(mock.last("/graph/map")?.body.workspace).toBe(first.root);

    await app.press("id:code-map-node-packages/a/src");
    await app.waitUntil(() => textIncludes(app, "ExternalDepLabelXYZ"));
    expect(textIncludes(app, "ExternalDepLabelXYZ")).toBe(true);

    await app.press("id:code-map-breadcrumb-root");
    await app.waitUntil(() => !mock.last("/graph/map")?.body.scope && app.shows("id:code-map-node-mod-a"));
    expect(!mock.last("/graph/map")?.body.scope).toBe(true);
    expect(app.shows("id:code-map-breadcrumb-root")).toBe(false);
  });

  test("AC-04 typing local node text filters without reloading map and node press selects and clears", async () => {
    const { mock, app } = await openCodeMap({
      "/graph/map": mapResp([
        mapNode("mod-alpha", { label: "AlphaCoreWidget", summary: "Alpha selected summary" }),
        mapNode("mod-beta", { label: "OtherBetaWidget", summary: "Beta summary" }),
      ]),
    });
    await app.waitFor("id:code-map-node-mod-alpha");
    const mapCalls = mock.count("/graph/map");

    await app.type("id:graph-search", "AlphaCore");
    await app.waitFor("id:code-map-search-node-mod-alpha");
    expect(app.shows("id:code-map-search-results")).toBe(true);
    expect(app.shows("id:code-map-search-node-mod-beta")).toBe(false);
    expect(mock.count("/graph/map")).toBe(mapCalls);

    await app.press("id:code-map-search-node-mod-alpha");
    await app.waitUntil(() => app.value("id:graph-search") === "");
    expect(app.value("id:graph-search")).toBe("");
    expect(app.shows("id:code-map-search-results")).toBe(false);
    await app.waitUntil(() => textIncludes(app, "Alpha selected summary"));
  });

  test("AC-04 query survives cancelled switch and resets to empty with root scope on confirmed switch", async () => {
    const { mock, app } = await openCodeMap(
      {
        "/open_project": second,
        "/graph/map": (body) => {
          if (body.scope === "pkg/shared") {
            return mapResp(
              [mapNode("drilled-file", { kind: "file", label: "a.ts", path: "pkg/shared/a.ts" })],
              { scope: "pkg/shared" },
            );
          }
          const isSecond = body.workspace === second.root;
          return mapResp([
            mapNode(isSecond ? "beta-card" : "alpha-card", {
              label: isSecond ? "Beta Card" : "Alpha Card",
              path: "pkg/shared",
            }),
          ]);
        },
      },
      [first, second],
    );
    await app.waitFor("id:code-map-node-alpha-card");
    await app.press("id:code-map-drill-alpha-card");
    await app.waitFor("id:code-map-node-drilled-file");
    expect(app.shows("id:code-map-breadcrumb-root")).toBe(true);
    await app.type("id:graph-search", "draftkeep");

    mock.set("/pick_project", { path: null });
    await app.press("id:settings-open");
    await app.press("id:settings-switch-project");
    await app.waitUntil(() => mock.count("/pick_project") === 1);
    await app.press("id:settings-close");
    expect(app.value("id:graph-search")).toBe("draftkeep");
    expect(app.shows("id:code-map-node-drilled-file")).toBe(true);

    mock.set("/pick_project", { path: second.root });
    await app.press("id:settings-open");
    await app.press("id:settings-switch-project");
    await app.waitUntil(() => mock.last("/graph/map")?.body.workspace === second.root);
    await app.press("id:settings-close");

    await app.waitFor("id:code-map-node-beta-card");
    expect(app.value("id:graph-search")).toBe("");
    expect(app.shows("id:code-map-breadcrumb-root")).toBe(false);
  });

  test("AC-05 duplicate-name symbol uses exact selection and map revision, impact uses context revision, module press closes symbol inspector", async () => {
    const symbols = [
      sym("src/one.rs", 3, "dup"),
      sym("src/two.rs", 9, "dup"),
    ];
    const { mock, app } = await openCodeMap({
      "/graph/map": mapResp(
        [mapNode("mod-a", { label: "Mod A", summary: "Module A selected summary" })],
        { metadata: meta(["local"], 11) },
      ),
      "/graph/search": { metadata: meta(["local"], 11), symbols, truncated: false },
      "/graph/context": (body) => ({
        context: {
          metadata: meta(["local"], 12),
          symbols_not_found: [],
          truncated: false,
          results: [
            {
              symbol: body.selection ?? symbols[1],
              signature: symbols[1].signature,
              freshness: "current",
              dependencies: [{ path: "src/caller.rs", line: 4 }],
            },
          ],
        },
      }),
      "/graph/impact": (body) => ({
        report: {
          symbol: body.selection ?? symbols[1],
          affected_files: [],
          total_files: 0,
          tests: [],
          truncated: false,
          freshness: "current",
        },
      }),
    });
    await app.waitFor("id:code-map-node-mod-a");
    await app.type("id:graph-search", "dup");
    await app.waitFor("id:code-map-search-symbol-1");
    await app.press("id:code-map-search-symbol-1");
    await app.waitFor("id:graph-tab-impact");

    expect(mock.last("/graph/context")?.body.selection).toEqual(symbols[1]);
    expect(mock.last("/graph/context")?.body.revision).toBe(11);
    expect(app.value("id:graph-search")).toBe("");

    await app.press("id:graph-tab-impact");
    await app.waitUntil(() => mock.count("/graph/impact") === 1);
    expect(mock.last("/graph/impact")?.body.selection).toEqual(symbols[1]);
    expect(mock.last("/graph/impact")?.body.revision).toBe(12);
    expect(app.shows("id:graph-tab-impact")).toBe(true);

    await app.press("id:code-map-node-mod-a");
    await app.waitUntil(
      () => !app.shows("id:graph-tab-impact") && textIncludes(app, "Module A selected summary"),
    );
    expect(app.shows("id:graph-tab-impact")).toBe(false);
    expect(textIncludes(app, "Module A selected summary")).toBe(true);
  });

  test("AC-05 file node selection fetches file symbols and row opens that exact symbol context", async () => {
    const fileSymbol = sym("src/direct.ts", 14, "fromFileRow");
    const { mock, app } = await openCodeMap({
      "/graph/map": mapResp([
        mapNode("src/direct.ts", { kind: "file", label: "direct.ts", path: "src/direct.ts" }),
      ]),
      "/graph/file-symbols": (body) => ({ metadata: meta(), path: body.path, symbols: [fileSymbol] }),
      "/graph/context": (body) => ({
        context: {
          metadata: meta(["local"], 3),
          symbols_not_found: [],
          truncated: false,
          results: [
            {
              symbol: body.selection ?? fileSymbol,
              signature: fileSymbol.signature,
              freshness: "current",
            },
          ],
        },
      }),
    });
    await app.waitFor("id:code-map-node-src/direct.ts");
    await app.press("id:code-map-node-src/direct.ts");
    await app.waitFor("id:code-map-file-symbol-0");
    expect(mock.last("/graph/file-symbols")?.body.path).toBe("src/direct.ts");

    await app.press("id:code-map-file-symbol-0");
    await app.waitFor("id:graph-tab-context");
    expect(mock.last("/graph/context")?.body.selection).toEqual(fileSymbol);
  });

  test("AC-06 stale out-of-order map response does not overwrite newer refresh result", async () => {
    const pending: { promise: Promise<CodeMapResponse>; resolve: (value: CodeMapResponse) => void }[] = [];
    let deferMode = false;
    const initial = mapResp([mapNode("init-node", { label: "Initial Node" })]);
    const { app } = await openCodeMap({
      "/graph/map": () => {
        if (!deferMode) return initial;
        let resolve!: (value: CodeMapResponse) => void;
        const promise = new Promise<CodeMapResponse>((r) => {
          resolve = r;
        });
        pending.push({ promise, resolve });
        return promise;
      },
    });
    await app.waitFor("id:code-map-node-init-node");
    deferMode = true;

    await app.press("id:code-map-refresh");
    await app.waitUntil(() => pending.length >= 1);
    await app.press("id:code-map-refresh");
    await app.waitUntil(() => pending.length >= 2);

    const newer = pending[1];
    const older = pending[0];
    newer.resolve(mapResp([mapNode("newer-B", { label: "Newer B" })]));
    await app.waitFor("id:code-map-node-newer-B");

    older.resolve(mapResp([mapNode("stale-A2", { label: "Stale A2" })]));
    await app.wait(80);
    expect(app.shows("id:code-map-node-newer-B")).toBe(true);
    expect(app.shows("id:code-map-node-stale-A2")).toBe(false);
  });

  test("AC-07 map refreshes on publication revision and provider changes, ignoring status progress", async () => {
    const data = projectOverview(first, { phase: "scanning", revision: 4, activeProvider: "builtin" });
    const version = { epoch: "host", project: 0, runs: 0, mission: 0, trace: 0 };
    const cardId = () => `m-${data.revision}-${data.activeProvider}`;
    const { mock, app } = await openCodeMap({
      "/sync/wait": () => ({ version: { ...version, project: ++version.project }, timedOut: false }),
      "/project/prepare": data,
      "/project/status": () => ({ ...data, updatedAt: ++data.updatedAt, files: ++data.files }),
      "/graph/map": () =>
        mapResp([mapNode(cardId(), { label: cardId() })], {
          metadata: meta([data.activeProvider], data.revision),
        }),
    });
    await app.waitFor(`id:code-map-node-${cardId()}`);
    const mapCount = mock.count("/graph/map");
    const statusReads = mock.count("/project/status");
    await app.waitUntil(() => mock.count("/project/status") >= statusReads + 2);
    expect(mock.count("/graph/map")).toBe(mapCount);
    expect(app.shows(`id:code-map-node-${cardId()}`)).toBe(true);

    data.revision = 5;
    await app.waitFor("id:code-map-node-m-5-builtin");
    expect(app.shows("id:code-map-node-m-4-builtin")).toBe(false);

    data.activeProvider = "external";
    await app.waitFor("id:code-map-node-m-5-external");
    expect(app.shows("id:code-map-node-m-5-external")).toBe(true);
    expect(mock.count("/graph/map") >= mapCount + 2).toBe(true);
  });

  test("AC-12 top file and symbol graph-open-file load file content into review overlay", async () => {
    const target = sym("src/symbol.rs", 7, "openIt");
    const { mock, app } = await openCodeMap({
      "/graph/map": mapResp([
        mapNode("mod-a", { label: "Mod A", top_files: ["src/top.rs", "src/second.rs"] }),
      ]),
      "/graph/search": { metadata: meta(), symbols: [target], truncated: false },
      "/graph/context": (body) => {
        const selected = body.selection ?? target;
        return {
          context: {
            metadata: meta(),
            symbols_not_found: [],
            truncated: false,
            results: [{ symbol: selected, signature: target.signature, freshness: "current" }],
          },
        };
      },
    });
    await app.waitFor("id:code-map-node-mod-a");
    await app.press("id:code-map-node-mod-a");
    await app.press("id:code-map-top-file-0");
    await app.waitUntil(() => mock.last("/file/content")?.body.path === "src/top.rs");
    await app.waitUntil(() => app.shows("id:review-editor") || app.shows("id:review-diff"));
    expect(mock.last("/file/content")?.body.path).toBe("src/top.rs");
    expect(app.shows("id:review-editor") || app.shows("id:review-diff")).toBe(true);

    await app.press("id:review-close");
    await app.waitUntil(() => !app.shows("id:review-editor") && !app.shows("id:review-diff"));

    await openSymbolViaSearch(app);
    await app.press("id:graph-open-file");
    await app.waitUntil(() => mock.last("/file/content")?.body.path === target.path);
    await app.waitUntil(() => app.shows("id:review-editor") || app.shows("id:review-diff"));
    expect(mock.last("/file/content")?.body.path).toBe(target.path);
  });

  test("AC-12 copy-verify copies module commands to clipboard without leaving the code map", async () => {
    const { app } = await openCodeMap({
      "/graph/map": mapResp([
        mapNode("mod-a", {
          label: "Mod A",
          commands: [
            { program: "cargo", args: ["test", "-p", "mod-a"], cwd: ".", source: "test", available: true },
          ],
        }),
      ]),
    });
    await app.waitFor("id:code-map-node-mod-a");
    await app.press("id:code-map-node-mod-a");
    await app.press("id:code-map-copy-verify");
    expect(app.clipboard()).toBe("cargo test -p mod-a");
    expect(app.shows("id:code-map-node-mod-a")).toBe(true);
    expect(app.shows("id:nav-verify")).toBe(false);
  });

  test("AC-12 discuss puts @ file mentions into chat draft and navigates without running", async () => {
    const { mock, app } = await openCodeMap({
      "/graph/map": mapResp([
        mapNode("mod-a", { label: "Mod A", top_files: ["src/app.rs", "src/helper.rs"] }),
      ]),
    });
    await app.waitFor("id:code-map-node-mod-a");
    await app.press("id:code-map-node-mod-a");
    await app.press("id:code-map-discuss");
    await app.waitFor("id:composer-input");
    await app.waitUntil(() => {
      const draft = app.value("id:composer-input") || "";
      return (
        draft.includes("@" + fileMention("src/app.rs")) &&
        draft.includes("@" + fileMention("src/helper.rs"))
      );
    });
    const draft = app.value("id:composer-input") || "";
    expect(draft).toContain("@" + fileMention("src/app.rs"));
    expect(draft).toContain("@" + fileMention("src/helper.rs"));
    expect(mock.count("/run")).toBe(0);
  });

  test("AC-13 AI summary is explicit-only, uses scope on drill-down, and offline summary renders without it", async () => {
    const { mock, app } = await openCodeMap({
      "/graph/map": (body) => {
        if (body.scope === "pkg/a") {
          return mapResp(
            [mapNode("pkg/a/child", { kind: "group", path: "pkg/a/child", label: "Child Group" })],
            { scope: "pkg/a" },
          );
        }
        return mapResp([
          mapNode("mod-a", {
            path: "pkg/a",
            label: "Mod A",
            summary: "Offline README summary",
            summary_source: "readme",
          }),
        ]);
      },
      "/graph/map/summarize": (body: CodeMapSummaryRequest) => ({
        graph_revision: 1,
        summaries: [
          { module_id: "mod-a", summary: "L1 AI summary text" },
          { module_id: "pkg/a/child", summary: "L2 AI summary text" },
          { module_id: body.scope || "mod-a", summary: "L1 AI summary text" },
        ],
      }),
    });
    await app.waitFor("id:code-map-node-mod-a");
    await app.press("id:code-map-node-mod-a");
    await app.waitUntil(() => textIncludes(app, "Offline README summary"));
    expect(mock.count("/graph/map/summarize")).toBe(0);

    const mapCalls = mock.count("/graph/map");
    await app.press("id:code-map-refresh");
    await app.waitUntil(() => mock.count("/graph/map") >= mapCalls + 1);
    await app.waitFor("id:code-map-node-mod-a");
    expect(mock.count("/graph/map/summarize")).toBe(0);

    await app.press("id:code-map-node-mod-a");
    await app.press("id:code-map-ai-summary");
    await app.waitUntil(() => mock.count("/graph/map/summarize") === 1);
    await app.waitUntil(() => textIncludes(app, "L1 AI summary text"));
    expect(mock.last("/graph/map/summarize")?.body.workspace).toBe(first.root);
    expect(mock.last("/graph/map/summarize")?.body.project_id).toBe(first.id);
    expect(!mock.last("/graph/map/summarize")?.body.scope).toBe(true);
    expect(textIncludes(app, "L1 AI summary text")).toBe(true);

    await app.press("id:code-map-drill-mod-a");
    await app.waitFor("id:code-map-node-pkg/a/child");
    await app.press("id:code-map-node-pkg/a/child");
    await app.press("id:code-map-ai-summary");
    await app.waitUntil(() => mock.count("/graph/map/summarize") === 2);
    expect(mock.last("/graph/map/summarize")?.body.scope).toBe("pkg/a");
  });

  test("AC-14 inference note renders for local and builtin providers with non-empty imports label", async () => {
    const target = sym("src/dup_a.rs", 3, "dup");
    for (const providers of [["local"], ["builtin"]]) {
      const { app } = await openCodeMap({
        "/graph/search": { metadata: meta(providers), symbols: [target], truncated: false },
        "/graph/context": (body) => ({
          context: {
            metadata: meta(providers),
            symbols_not_found: [],
            truncated: false,
            results: [
              {
                symbol: body.selection ?? target,
                signature: target.signature,
                freshness: "current",
                dependencies: [{ path: "src/importer.rs", line: 2 }],
              },
            ],
          },
        }),
      });
      await openSymbolViaSearch(app);
      await app.waitUntil(() => textIncludes(app, target.name));
      expect(textIncludes(app, target.name)).toBe(true);
      expect(textIncludes(app, NOTE)).toBe(true);
      expect(textIncludes(app, "被谁导入")).toBe(true);
    }
  });

  test("AC-14 inference note omitted for codegraph-only provider while symbol detail still renders", async () => {
    const target = sym("src/dup_b.rs", 5, "dup");
    const { app } = await openCodeMap({
      "/graph/search": { metadata: meta(["codegraph"]), symbols: [target], truncated: false },
      "/graph/context": (body) => ({
        context: {
          metadata: meta(["codegraph"], 9),
          symbols_not_found: [],
          truncated: false,
          results: [
            {
              symbol: body.selection ?? target,
              signature: target.signature,
              freshness: "current",
              dependencies: [{ path: "src/importer.rs", line: 2 }],
            },
          ],
        },
      }),
    });
    await openSymbolViaSearch(app);
    expect(textIncludes(app, target.name)).toBe(true);
    expect(app.shows("id:graph-tab-context")).toBe(true);
    expect(app.shows("id:graph-tab-impact")).toBe(true);
    expect(textIncludes(app, NOTE)).toBe(false);
  });
});

describe("Code Map zoom interactions", () => {
  test("zoom controls update indicator and keep scaled card hit testing and reset accurate", async () => {
    const { app } = await openCodeMap({
      "/graph/map": mapResp(
        [
          mapNode("mod-a", { label: "Module A", summary: "Summary of module A", layer: 0 }),
          mapNode("mod-b", { label: "Module B", summary: "Summary of module B", layer: 1 }),
          mapNode("mod-c", { label: "Module C", summary: "Summary of module C", layer: 2 }),
        ],
        { edges: [mapEdge("mod-a", "mod-b"), mapEdge("mod-b", "mod-c")] },
      ),
    });
    await app.waitFor("id:code-map-node-mod-b");
    await app.press("id:code-map-zoom-in");
    await app.press("id:code-map-zoom-in");
    expect(app.texts("id:code-map-zoom-reset").join(" ")).toContain("156%");

    await app.press("id:code-map-node-mod-b");
    await app.waitUntil(() => app.texts("id:code-map-inspector").join(" ").includes("Summary of module B"));

    await app.press("id:code-map-zoom-out");
    await app.press("id:code-map-fit-width");
    expect(app.texts("id:code-map-zoom-reset").join(" ")).toContain("100%");

    await app.press("id:code-map-node-mod-c");
    await app.waitUntil(() => app.texts("id:code-map-inspector").join(" ").includes("Summary of module C"));

    await app.press("id:code-map-zoom-in");
    await app.press("id:code-map-pan-reset");
    expect(app.texts("id:code-map-zoom-reset").join(" ")).toContain("100%");
    await app.press("id:code-map-drill-mod-b");
    await app.waitUntil(() => app.shows("id:code-map-breadcrumb-root"));
  });
});
