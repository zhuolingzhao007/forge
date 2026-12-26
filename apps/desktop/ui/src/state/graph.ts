import { signal } from "nsh";
import { api } from "../api";
import type { ProjectContext } from "./core";
import type { CodeSymbol, GraphContextResponse, GraphImpactResponse, GraphSearchResponse } from "../types";

export function createGraph(core: ProjectContext) {
  const graphQuery = signal("");
  const graphResults = signal<CodeSymbol[]>([]);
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

  const graphWorkspace = () => core.project()?.root;

  const searchGraphSymbols = async () => {
    if (graphSearchTimer !== undefined) {
      clearTimeout(graphSearchTimer);
      graphSearchTimer = undefined;
    }
    const root = graphWorkspace();
    if (!root) {
      graphResults.set([]);
      graphResultsTruncated.set(false);
      return;
    }
    const seq = ++graphSearchSeq;
    graphListBusy.set(true);
    try {
      const res = (await api("/graph/search", {
        workspace: root,
        query: graphQuery().trim(),
        limit: 80,
      })) as GraphSearchResponse;
      if (seq !== graphSearchSeq || graphWorkspace() !== root) return;
      graphResults.set(res.symbols || []);
      graphResultsTruncated.set(!!res.truncated);
    } catch (err) {
      if (seq === graphSearchSeq) core.setNotice("搜索符号失败: " + String(err));
    } finally {
      if (seq === graphSearchSeq) graphListBusy.set(false);
    }
  };

  const setGraphQuery = (value: string) => {
    graphQuery.set(value);
    if (graphSearchTimer !== undefined) clearTimeout(graphSearchTimer);
    graphSearchTimer = setTimeout(() => {
      graphSearchTimer = undefined;
      void searchGraphSymbols();
    }, 250);
  };

  const runGraphImpact = async () => {
    const root = graphWorkspace();
    const symbol = (graphContext()?.context.results || [])[0]?.symbol;
    if (!root || !symbol) return;
    const contextSeq = graphContextSeq;
    const seq = ++graphImpactSeq;
    graphBusy.set(true);
    try {
      const res = (await api("/graph/impact", {
        workspace: root,
        symbol: symbol.name,
        depth: Number(graphDepth()) || 2,
      })) as GraphImpactResponse;
      if (contextSeq !== graphContextSeq || seq !== graphImpactSeq || graphWorkspace() !== root) return;
      graphImpact.set(res);
    } catch (err) {
      if (contextSeq === graphContextSeq && seq === graphImpactSeq) core.setNotice("影响分析失败: " + String(err));
    } finally {
      if (contextSeq === graphContextSeq && seq === graphImpactSeq) graphBusy.set(false);
    }
  };

  const selectGraphSymbol = async (name: string) => {
    const root = graphWorkspace();
    const symbol = name.trim();
    if (!root || !symbol) return;
    const seq = ++graphContextSeq;
    graphBusy.set(true);
    graphImpact.set(null);
    try {
      const res = (await api("/graph/context", {
        workspace: root,
        symbols: [symbol],
        depth: 1,
        max_tokens: 6000,
      })) as GraphContextResponse;
      if (seq !== graphContextSeq || graphWorkspace() !== root) return;
      graphContext.set(res);
    } catch (err) {
      if (seq === graphContextSeq) core.setNotice("查询代码图失败: " + String(err));
    } finally {
      if (seq === graphContextSeq) graphBusy.set(false);
    }
    if (seq === graphContextSeq && graphTab() === "impact" && graphContext()?.context.results?.[0]) {
      void runGraphImpact();
    }
  };

  const setGraphTab = (tab: "context" | "impact") => {
    graphTab.set(tab);
    if (tab === "impact" && !graphImpact()) void runGraphImpact();
  };

  const setGraphDepth = (value: string) => {
    graphDepth.set(value);
    if (graphTab() === "impact" && graphContext()?.context.results?.[0]) void runGraphImpact();
  };

  const resetGraph = () => {
    if (graphSearchTimer !== undefined) {
      clearTimeout(graphSearchTimer);
      graphSearchTimer = undefined;
    }
    graphSearchSeq += 1;
    graphContextSeq += 1;
    graphImpactSeq += 1;
    graphQuery.set("");
    graphResults.set([]);
    graphResultsTruncated.set(false);
    graphContext.set(null);
    graphImpact.set(null);
    graphTab.set("context");
    graphBusy.set(false);
    graphListBusy.set(false);
  };

  return {
    graphQuery, graphResults, graphResultsTruncated, graphListBusy, graphContext, graphImpact, graphTab, graphDepth, graphBusy,
    loadGraphSymbols: searchGraphSymbols, searchGraphSymbols, setGraphQuery, selectGraphSymbol, runGraphImpact,
    setGraphTab, setGraphDepth, resetGraph,
  };
}

export type GraphState = ReturnType<typeof createGraph>;
