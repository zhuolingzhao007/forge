import type { CodeMapEdge, CodeMapNode } from "../api/generated";
import { t } from "../i18n";

export const OTHER_MAP_NODE_ID = "__other__";
export const CARD_SUMMARY_PREVIEW_LEN = 34;

export type AiSummaryCache = Record<string, { summary: string; revision: number }>;

export function codeMapNodeLabel(node: CodeMapNode): string {
  return node.id === OTHER_MAP_NODE_ID ? t("graph.mapOtherNodes") : node.label;
}

export function freshAiSummaryFor(
  node: CodeMapNode,
  cache: AiSummaryCache,
  revision: number | undefined,
): string | null {
  const entry = cache[node.id];
  return entry && entry.revision === revision ? entry.summary : null;
}

export function codeMapFullSummary(
  node: CodeMapNode,
  cache: AiSummaryCache,
  revision: number | undefined,
): string {
  return freshAiSummaryFor(node, cache, revision) ?? node.summary ?? t("graph.mapNoSummary");
}

export function codeMapCardSummary(
  node: CodeMapNode,
  cache: AiSummaryCache,
  revision: number | undefined,
): string {
  const raw = freshAiSummaryFor(node, cache, revision) ?? node.summary ?? "";
  if (!raw) return "";
  return raw.length > CARD_SUMMARY_PREVIEW_LEN
    ? raw.slice(0, CARD_SUMMARY_PREVIEW_LEN) + "…"
    : raw;
}

export function codeMapSourceLabel(
  node: CodeMapNode,
  cache: AiSummaryCache,
  revision: number | undefined,
): string | null {
  if (freshAiSummaryFor(node, cache, revision) !== null) return t("graph.mapSourceAi");
  if (!node.summary) return null;
  if (node.summary_source === "manifest") return t("graph.mapSourceManifest");
  if (node.summary_source === "readme") return t("graph.mapSourceReadme");
  return null;
}

export function codeMapHasStaleAi(
  node: CodeMapNode,
  cache: AiSummaryCache,
  revision: number | undefined,
): boolean {
  const entry = cache[node.id];
  return !!entry && entry.revision !== revision;
}

export function adjacentMapNodeIds(edges: CodeMapEdge[], selectedId: string | null): Set<string> {
  const set = new Set<string>();
  if (!selectedId) return set;
  for (const e of edges) {
    if (e.to === selectedId) set.add(e.from);
    if (e.from === selectedId) set.add(e.to);
  }
  return set;
}

/** Neighbor nodes in the current view along `direction` (`upstream` = dependents, `downstream` = dependencies). */
export function relatedMapNodes(
  nodes: CodeMapNode[],
  edges: CodeMapEdge[],
  nodeId: string,
  direction: "upstream" | "downstream",
): CodeMapNode[] {
  const ids = new Set<string>();
  for (const e of edges) {
    if (direction === "upstream" && e.to === nodeId) ids.add(e.from);
    if (direction === "downstream" && e.from === nodeId) ids.add(e.to);
  }
  return nodes.filter((item) => ids.has(item.id));
}

export function filterLocalCodeMapNodes(nodes: CodeMapNode[], query: string): CodeMapNode[] {
  const q = query.trim().toLowerCase();
  if (!q) return [];
  return nodes
    .filter(
      (n) =>
        n.label.toLowerCase().includes(q)
        || codeMapNodeLabel(n).toLowerCase().includes(q)
        || n.path.toLowerCase().includes(q),
    )
    .slice(0, 8);
}
