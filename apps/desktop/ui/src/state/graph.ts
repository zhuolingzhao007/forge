import { signal } from "nsh";
import { t } from "../i18n";
import { api as desktopApi } from "../api";
import type { QueryMetadata } from "../api/generated";
import type { ProjectContext } from "./core";
import type { CodeSymbol, GraphContextResponse, GraphImpactResponse } from "../types";

export function createGraph(core: ProjectContext, api = desktopApi) {
  const graphQuery = signal("");
  const graphResults = signal<CodeSymbol[]>([]);
  const graphMetadata = signal<QueryMetadata | null>(null);
  const graphResultsTruncated = signal(false);
  const graphListBusy = signal(false);
  const graphContext = signal<GraphContextResponse | null>(null);
  const graphImpact = signal<GraphImpactResponse | null>(null);
  const graphTab = signal<"context" | "impact">("context");
  const graphDepth = signal("2");
  const graphBusy = signal(false);
  let graphSearchTimer: number | undefined;
  let graphSearchSeq = 0;
  let graphContextSeq = 0;
  let graphImpactSeq = 0;
  let loadedPublication: string | null = null;

  const graphWorkspace = () => core.project()?.root;

  const searchGraphSymbols = async () => {
    if (graphSearchTimer !== undefined) {
      clearTimeout(graphSearchTimer);
      graphSearchTimer = undefined;
    }
    const project = core.project();
    if (!project) {
      graphResults.set([]);
      graphMetadata.set(null);
      graphResultsTruncated.set(false);
      return;
    }
    const seq = ++graphSearchSeq;
    graphListBusy.set(true);
    try {
      const res = await api("/graph/search", {
        workspace: project.root,
        project_id: project.id,
        query: graphQuery().trim(),
        limit: 80,
      });
      if (seq !== graphSearchSeq || graphWorkspace() !== project.root) return;
      graphResults.set(res.symbols || []);
      graphMetadata.set(res.metadata);
      graphResultsTruncated.set(!!res.truncated);
      return res;
    } catch (err) {
      if (seq === graphSearchSeq) core.setNotice(t("error.symbolSearchFailed") + String(err));
    } finally {
      if (seq === graphSearchSeq) graphListBusy.set(false);
    }
  };

  const setGraphQuery = (value: string) => {
    graphQuery.set(value);
    graphSearchSeq += 1;
    if (graphSearchTimer !== undefined) clearTimeout(graphSearchTimer);
    graphSearchTimer = setTimeout(() => {
      graphSearchTimer = undefined;
      void searchGraphSymbols();
    }, 250);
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
      if (contextSeq === graphContextSeq && seq === graphImpactSeq) core.setNotice(t("error.impactAnalysisFailed") + String(err));
    } finally {
      if (contextSeq === graphContextSeq && seq === graphImpactSeq) graphBusy.set(false);
    }
  };

  const selectGraphSymbol = async (symbol: CodeSymbol) => {
    const root = graphWorkspace();
    if (!root) return;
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

  // Related symbols carry names only. Resolve against the originating file
  // before asking for a definition so overloaded methods stay distinguishable.
  const selectRelatedSymbol = async (name: string) => {
    const current = graphContext()?.context.results[0]?.symbol;
    if (!current) return;
    const seq = graphContextSeq;
    graphQuery.set(name);
    const result = await searchGraphSymbols();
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

  const clearGraphResults = () => {
    if (graphSearchTimer !== undefined) {
      clearTimeout(graphSearchTimer);
      graphSearchTimer = undefined;
    }
    graphSearchSeq += 1;
    graphContextSeq += 1;
    graphImpactSeq += 1;
    graphResults.set([]);
    graphMetadata.set(null);
    graphResultsTruncated.set(false);
    graphContext.set(null);
    graphImpact.set(null);
    graphTab.set("context");
    graphBusy.set(false);
    graphListBusy.set(false);
  };

  const resetGraph = () => {
    loadedPublication = null;
    graphQuery.set("");
    clearGraphResults();
  };

  const loadGraphSymbols = async (publication: string | null) => {
    if (loadedPublication !== publication) {
      loadedPublication = publication;
      clearGraphResults();
    }
    if (publication !== null) await searchGraphSymbols();
  };

  return {
    graphQuery, graphResults, graphResultsTruncated, graphListBusy, graphContext, graphImpact, graphTab, graphDepth, graphBusy,
    graphMetadata, loadGraphSymbols, searchGraphSymbols, setGraphQuery, selectGraphSymbol,
    selectRelatedSymbol, runGraphImpact,
    setGraphTab, setGraphDepth, resetGraph,
  };
}

export type GraphState = ReturnType<typeof createGraph>;
