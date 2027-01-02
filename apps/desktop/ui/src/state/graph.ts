import { signal } from "nsh";
import { t } from "../i18n";
import { api as desktopApi } from "../api";
import type {
  CodeMapResponse,
  GraphSearchResponse,
  QueryMetadata,
  SymbolInfo,
} from "../api/generated";
import type { ProjectContext } from "./core";
import type { PublicState } from "./publicState";
import type { CodeSymbol, GraphContextResponse, GraphImpactResponse } from "../types";

export type CodeMapAiEntry = { summary: string; revision: number };

/**
 * Code Map page state: project/module/file map snapshots and selection plus the
 * on-demand L3 symbol inspector (`graphContext` / `graphImpact`). Async requests
 * guard by sequence number and workspace root so stale responses never replace newer ones.
 */
export function createGraph(core: ProjectContext, api = desktopApi) {
  // Map overview and drill-down state.
  const codeMap = signal<CodeMapResponse | null>(null);
  const codeMapBusy = signal(false);
  const codeMapScope = signal("");
  const codeMapSelectedId = signal<string | null>(null);
  const codeMapQuery = signal("");
  const codeMapSearchResults = signal<CodeSymbol[]>([]);
  const codeMapSearchBusy = signal(false);
  const aiSummaries = signal<Record<string, CodeMapAiEntry>>({});
  const aiSummaryBusy = signal(false);

  // L3 file / symbol inspector state.
  const fileSymbols = signal<SymbolInfo[]>([]);
  const fileSymbolsBusy = signal(false);
  const graphSymbolActive = signal(false);
  const graphContext = signal<GraphContextResponse | null>(null);
  const graphImpact = signal<GraphImpactResponse | null>(null);
  const graphTab = signal<"context" | "impact">("context");
  const graphDepth = signal("2");
  const graphBusy = signal(false);
  const graphMetadata = signal<QueryMetadata | null>(null);

  let graphSearchTimer: number | undefined;
  let graphSearchSeq = 0;
  let graphContextSeq = 0;
  let graphImpactSeq = 0;
  let mapSeq = 0;
  let fileSymbolsSeq = 0;
  let aiSummarySeq = 0;
  let loadedKey: string | null = null;
  let lastPublication: string | null = null;
  let lastLoadedPublication: string | null = null;

  const graphWorkspace = () => core.project()?.root;

  const querySymbols = async (query: string, limit = 12): Promise<GraphSearchResponse | null> => {
    const project = core.project();
    if (!project) return null;
    const root = project.root;
    const seq = ++graphSearchSeq;
    try {
      const res = await api("/graph/search", {
        workspace: root,
        project_id: project.id,
        query: query.trim(),
        limit,
      });
      if (seq !== graphSearchSeq || graphWorkspace() !== root) return null;
      return res;
    } catch {
      return null;
    }
  };

  const loadCodeMap = async (publication: string | null, force = false): Promise<void> => {
    lastPublication = publication;
    const project = core.project();
    if (!project) {
      mapSeq += 1;
      codeMap.set(null);
      codeMapBusy.set(false);
      graphMetadata.set(null);
      loadedKey = null;
      lastLoadedPublication = null;
      return;
    }
    const scope = codeMapScope();
    const key = JSON.stringify([publication, scope]);
    if (!force && loadedKey === key && codeMap() !== null) return;

    if (publication !== lastLoadedPublication) {
      clearCodeMapSymbol();
      codeMapSelectedId.set(null);
      lastLoadedPublication = publication;
    }
    loadedKey = key;

    const root = project.root;
    const seq = ++mapSeq;
    codeMapBusy.set(true);
    try {
      const res = await api("/graph/map", {
        workspace: root,
        project_id: project.id,
        scope: scope ? scope : undefined,
      });
      if (seq !== mapSeq || graphWorkspace() !== root) return;
      codeMap.set(res);
      graphMetadata.set(res.metadata);
      const selected = codeMapSelectedId();
      if (selected !== null && !res.nodes.some((node) => node.id === selected)) {
        codeMapSelectedId.set(null);
      }
    } catch (err) {
      if (seq === mapSeq && graphWorkspace() === root) {
        core.setNotice(t("graph.mapLoadFailed") + String(err));
      }
    } finally {
      if (seq === mapSeq) codeMapBusy.set(false);
    }
  };

  const reloadCodeMap = () => loadCodeMap(lastPublication, true);

  const setCodeMapScope = (scope: string): Promise<void> => {
    const trimmed = scope.trim().replace(/\/+$/, "");
    const next = trimmed === "." ? "" : trimmed;
    codeMapScope.set(next);
    codeMapSelectedId.set(null);
    fileSymbolsSeq += 1;
    fileSymbols.set([]);
    fileSymbolsBusy.set(false);
    clearCodeMapSymbol();
    return loadCodeMap(lastPublication, true);
  };

  const clearCodeMapSymbol = () => {
    graphContextSeq += 1;
    graphImpactSeq += 1;
    graphSymbolActive.set(false);
    graphContext.set(null);
    graphImpact.set(null);
    graphTab.set("context");
    graphBusy.set(false);
  };

  const runGraphImpact = async () => {
    const root = graphWorkspace();
    const context = graphContext()?.context;
    const symbol = context?.results[0]?.symbol;
    if (!root || !context || !symbol) return;
    const contextSeq = graphContextSeq;
    const seq = ++graphImpactSeq;
    graphBusy.set(true);
    try {
      const res = await api("/graph/impact", {
        workspace: root,
        project_id: core.project()?.id,
        symbol: symbol.name,
        selection: symbol,
        revision: context.metadata.graph_revision,
        depth: Number(graphDepth()) || 2,
      });
      if (contextSeq !== graphContextSeq || seq !== graphImpactSeq || graphWorkspace() !== root) return;
      graphImpact.set(res);
    } catch (err) {
      if (contextSeq === graphContextSeq && seq === graphImpactSeq) {
        core.setNotice(t("error.impactAnalysisFailed") + String(err));
      }
    } finally {
      if (contextSeq === graphContextSeq && seq === graphImpactSeq) graphBusy.set(false);
    }
  };

  const selectGraphSymbol = async (symbol: CodeSymbol) => {
    const root = graphWorkspace();
    if (!root) return;
    graphSymbolActive.set(true);
    const seq = ++graphContextSeq;
    graphBusy.set(true);
    graphContext.set(null);
    graphImpact.set(null);
    try {
      const res = await api("/graph/context", {
        workspace: root,
        project_id: core.project()?.id,
        symbols: [symbol.name],
        selection: symbol,
        revision: graphMetadata()?.graph_revision,
        depth: 1,
        max_tokens: 6000,
      });
      if (seq !== graphContextSeq || graphWorkspace() !== root) return;
      graphContext.set(res);
      if (!res.context.results.length) core.setNotice(t("graph.symbolChangedHint"));
    } catch (err) {
      if (seq === graphContextSeq) core.setNotice(t("graph.queryFailed") + String(err));
    } finally {
      if (seq === graphContextSeq) graphBusy.set(false);
    }
    if (seq === graphContextSeq && graphTab() === "impact" && graphContext()?.context.results?.[0]) {
      void runGraphImpact();
    }
  };

  const selectCodeMapNode = (id: string | null): void => {
    clearCodeMapSymbol();
    codeMapSelectedId.set(id);
    const node = id === null ? null : (codeMap()?.nodes || []).find((item) => item.id === id) || null;
    const root = graphWorkspace();
    const seq = ++fileSymbolsSeq;
    if (!node || node.kind !== "file") {
      fileSymbols.set([]);
      fileSymbolsBusy.set(false);
      return;
    }
    fileSymbols.set([]);
    if (!root) {
      fileSymbolsBusy.set(false);
      return;
    }
    fileSymbolsBusy.set(true);
    void (async () => {
      try {
        const res = await api("/graph/file-symbols", {
          workspace: root,
          project_id: core.project()?.id,
          path: node.path,
        });
        if (seq !== fileSymbolsSeq || graphWorkspace() !== root || codeMapSelectedId() !== node.id) return;
        fileSymbols.set(res.symbols || []);
      } catch (err) {
        if (seq === fileSymbolsSeq && codeMapSelectedId() === node.id) {
          core.setNotice(t("graph.queryFailed") + String(err));
        }
      } finally {
        if (seq === fileSymbolsSeq) fileSymbolsBusy.set(false);
      }
    })();
  };

  const openCodeMapSymbol = async (symbol: CodeSymbol) => {
    fileSymbolsSeq += 1;
    setCodeMapQuery("");
    await selectGraphSymbol(symbol);
  };

  const setCodeMapQuery = (value: string) => {
    codeMapQuery.set(value);
    graphSearchSeq += 1;
    if (graphSearchTimer !== undefined) {
      clearTimeout(graphSearchTimer);
      graphSearchTimer = undefined;
    }
    if (value.trim() === "") {
      codeMapSearchResults.set([]);
      codeMapSearchBusy.set(false);
      return;
    }
    const root = graphWorkspace();
    if (!root) return;
    graphSearchTimer = setTimeout(() => {
      graphSearchTimer = undefined;
      void (async () => {
        const project = core.project();
        if (!project || project.root !== root) return;
        const seq = ++graphSearchSeq;
        codeMapSearchBusy.set(true);
        try {
          const res = await api("/graph/search", {
            workspace: root,
            project_id: project.id,
            query: value.trim(),
            limit: 12,
          });
          if (seq !== graphSearchSeq || graphWorkspace() !== root) return;
          codeMapSearchResults.set(res.symbols || []);
        } catch {
          if (seq === graphSearchSeq) codeMapSearchResults.set([]);
        } finally {
          if (seq === graphSearchSeq) codeMapSearchBusy.set(false);
        }
      })();
    }, 200);
  };

  const selectRelatedSymbol = async (name: string) => {
    const current = graphContext()?.context.results[0]?.symbol;
    if (!current) return;
    const seq = graphContextSeq;
    const result = await querySymbols(name, 50);
    if (!result || seq !== graphContextSeq) return;
    const matches = result.symbols.filter((symbol) => symbol.name === name && symbol.path === current.path);
    if (matches.length === 1 && !result.truncated) await selectGraphSymbol(matches[0]);
    else core.setNotice(t("graph.selectDefinitionPrompt"));
  };

  const setGraphTab = (tab: "context" | "impact") => {
    graphTab.set(tab);
    if (tab === "impact" && !graphImpact()) void runGraphImpact();
  };

  const setGraphDepth = (value: string) => {
    graphDepth.set(value);
    if (graphTab() === "impact" && graphContext()?.context.results?.[0]) void runGraphImpact();
  };

  const requestCodeMapAiSummaries = async () => {
    const project = core.project();
    if (!project || aiSummaryBusy()) return;
    const root = project.root;
    const scope = codeMapScope();
    const seq = ++aiSummarySeq;
    aiSummaryBusy.set(true);
    try {
      const res = await api("/graph/map/summarize", {
        workspace: root,
        project_id: project.id,
        scope: scope ? scope : undefined,
      });
      if (seq !== aiSummarySeq || graphWorkspace() !== root) return;
      const next = { ...aiSummaries() };
      for (const item of res.summaries || []) {
        next[item.module_id] = { summary: item.summary, revision: res.graph_revision };
      }
      aiSummaries.set(next);
    } catch (err) {
      if (seq === aiSummarySeq && graphWorkspace() === root) {
        core.setNotice(t("graph.queryFailed") + String(err));
      }
    } finally {
      if (seq === aiSummarySeq) aiSummaryBusy.set(false);
    }
  };

  const resetGraph = () => {
    if (graphSearchTimer !== undefined) {
      clearTimeout(graphSearchTimer);
      graphSearchTimer = undefined;
    }
    graphSearchSeq += 1;
    graphContextSeq += 1;
    graphImpactSeq += 1;
    mapSeq += 1;
    fileSymbolsSeq += 1;
    aiSummarySeq += 1;
    loadedKey = null;
    lastPublication = null;
    lastLoadedPublication = null;
    codeMap.set(null);
    codeMapBusy.set(false);
    codeMapScope.set("");
    codeMapSelectedId.set(null);
    codeMapQuery.set("");
    codeMapSearchResults.set([]);
    codeMapSearchBusy.set(false);
    aiSummaries.set({});
    aiSummaryBusy.set(false);
    fileSymbols.set([]);
    fileSymbolsBusy.set(false);
    clearCodeMapSymbol();
    graphMetadata.set(null);
  };

  return {
    codeMap, codeMapBusy, codeMapScope, codeMapSelectedId, codeMapQuery, codeMapSearchResults,
    codeMapSearchBusy, aiSummaries, aiSummaryBusy, fileSymbols, fileSymbolsBusy, graphSymbolActive,
    graphContext, graphImpact, graphTab, graphDepth, graphBusy, graphMetadata,
    loadCodeMap, reloadCodeMap, setCodeMapScope, selectCodeMapNode, setCodeMapQuery,
    openCodeMapSymbol, clearCodeMapSymbol, requestCodeMapAiSummaries,
    selectGraphSymbol, selectRelatedSymbol, runGraphImpact, setGraphTab, setGraphDepth, resetGraph,
  };
}

export type GraphState = PublicState<ReturnType<typeof createGraph>>;
