import type { CodeMapEdge, CodeMapNode } from "../api/generated";
import { routeCodeMapEdges } from "./codeMapRoute";
import { labelCodeMapRoutes } from "./codeMapLabels";

export const CODE_MAP_OTHER_ID = "__other__";
export const CODE_MAP_CARD_W = 212;
export const CODE_MAP_CARD_H = 144;

export type CodeMapDirection = "rows" | "columns";

export type CodeMapBox = { x: number; y: number; w: number; h: number };
export type CodeMapRoute = {
  edgeKey: string;
  from: string;
  to: string;
  kind: CodeMapEdge["kind"];
  points: { x: number; y: number }[];
  label?: { text: string; box: CodeMapBox; anchor: { x: number; y: number } };
};
export type CodeMapColumn = { layer: number; x: number; w: number };
/** Layer lane background rect (includes header strip of `headerH` at top). */
export type CodeMapLayerBand = { layer: number; x: number; y: number; w: number; h: number; headerH: number };

export type CodeMapLayout = {
  direction: CodeMapDirection;
  width: number;
  height: number;
  columns: CodeMapColumn[];
  bands: CodeMapLayerBand[];
  boxes: Record<string, CodeMapBox>;
  routes: CodeMapRoute[];
};

export type CodeMapLayoutOptions = {
  direction?: CodeMapDirection;
  availableWidth?: number;
  cardWidth?: number;
  cardHeight?: number;
  columnGap?: number;
  rowGap?: number;
  padX?: number;
  padTop?: number;
};

/** Canonical native header pill bounds inside a lane band (shared by view, router and tests). */
export function headerPillBox(band: CodeMapLayerBand): CodeMapBox {
  return {
    x: band.x + 12,
    y: band.y + (band.headerH - 20) / 2,
    w: 108,
    h: 20,
  };
}

function sortedNodesAndLayers(model: { nodes: CodeMapNode[]; edges: CodeMapEdge[] }) {
  const sortedNodes = [...model.nodes].sort(
    (a, b) => a.layer - b.layer || a.path.localeCompare(b.path) || a.id.localeCompare(b.id),
  );
  const layers = [...new Set(sortedNodes.map((n) => n.layer))].sort((a, b) => a - b);
  const predecessors = new Map<string, Set<string>>();
  for (const edge of model.edges) {
    const ids = predecessors.get(edge.to) ?? new Set<string>();
    ids.add(edge.from);
    predecessors.set(edge.to, ids);
  }
  const positions = new Map<string, number>();
  const ordered: CodeMapNode[] = [];
  for (const layer of layers) {
    const group = sortedNodes.filter((node) => node.layer === layer);
    const ranks = new Map(group.map((node, index) => {
      const parents = [...(predecessors.get(node.id) ?? [])]
        .map((id) => positions.get(id))
        .filter((position): position is number => position !== undefined)
        .sort((a, b) => a - b);
      const rank = parents.length > 0
        ? parents.reduce((sum, position) => sum + position, 0) / parents.length
        : (index + 0.5) / group.length;
      return [node.id, rank];
    }));
    group.sort((a, b) => ranks.get(a.id)! - ranks.get(b.id)! || a.path.localeCompare(b.path) || a.id.localeCompare(b.id));
    group.forEach((node, index) => positions.set(node.id, (index + 0.5) / group.length));
    ordered.push(...group);
  }
  return { sortedNodes: ordered, layers };
}

function computeColumnsLayout(
  model: { nodes: CodeMapNode[]; edges: CodeMapEdge[] },
  opts?: CodeMapLayoutOptions,
): CodeMapLayout {
  const cardWidth = Math.max(40, opts?.cardWidth ?? CODE_MAP_CARD_W);
  const cardHeight = Math.max(24, opts?.cardHeight ?? CODE_MAP_CARD_H);
  const columnGap = Math.max(28, opts?.columnGap ?? 64);
  const rowGap = Math.max(24, opts?.rowGap ?? 44);
  const padX = Math.max(0, opts?.padX ?? 28);
  const pitchY = cardHeight + rowGap;

  const { sortedNodes, layers } = sortedNodesAndLayers(model);
  const colIdxByLayer = new Map<number, number>();
  layers.forEach((l, i) => colIdxByLayer.set(l, i));

  const countByCol: number[] = layers.map(() => 0);
  for (const node of sortedNodes) countByCol[colIdxByLayer.get(node.layer) ?? 0] += 1;

  const maxRows = countByCol.reduce((m, n) => (n > m ? n : m), 0);
  const colContentH = maxRows > 0 ? maxRows * cardHeight + (maxRows - 1) * rowGap : 0;
  const naturalColumnsW = layers.length * cardWidth + Math.max(0, layers.length - 1) * columnGap;
  const startX = padX;

  const columns: CodeMapColumn[] = layers.map((layer, i) => ({
    layer,
    x: startX + i * (cardWidth + columnGap),
    w: cardWidth,
  }));

  const colStartY = countByCol.map((count) => {
    const h = count > 0 ? count * cardHeight + (count - 1) * rowGap : 0;
    return 108 + Math.round((colContentH - h) / 2);
  });
  const cursorByCol: number[] = layers.map(() => 0);
  const boxes: Record<string, CodeMapBox> = {};

  for (const node of sortedNodes) {
    const colIdx = colIdxByLayer.get(node.layer) ?? 0;
    const slot = cursorByCol[colIdx];
    cursorByCol[colIdx] = slot + 1;
    boxes[node.id] = {
      x: columns[colIdx].x,
      y: colStartY[colIdx] + slot * pitchY,
      w: cardWidth,
      h: cardHeight,
    };
  }

  const width = Math.max(startX + naturalColumnsW + padX, naturalColumnsW + 2 * padX);
  const bands: CodeMapLayerBand[] = columns.map((col, i) => ({
    layer: col.layer,
    x: col.x - 12,
    y: colStartY[i] - 44,
    w: cardWidth + 24,
    h: (countByCol[i] > 0 ? countByCol[i] * cardHeight + (countByCol[i] - 1) * rowGap : 0) + 58,
    headerH: 28,
  }));
  const height = bands.reduce((m, b) => Math.max(m, b.y + b.h), 0) + 28;

  const routes = routeCodeMapEdges(
    model.edges,
    { width, height, boxes },
    {
      cards: Object.entries(boxes).map(([id, box]) => ({ id, box })),
      pills: bands.map(headerPillBox),
    },
    "columns",
  );

  return { direction: "columns", width, height, columns, bands, boxes, routes };
}

const OUTER_PAD = 12;
const BAND_PAD_X = 14;
const BAND_HEADER_H = 32;
const BAND_TOP_CORRIDOR = 44;
const ROW_CORRIDOR = 46;
const LAYER_OUTER_GAP = 22;

function computeRowsLayout(
  model: { nodes: CodeMapNode[]; edges: CodeMapEdge[] },
  opts?: CodeMapLayoutOptions,
): CodeMapLayout {
  const cardHeight = Math.max(24, opts?.cardHeight ?? CODE_MAP_CARD_H);
  const gapX = 40;
  const marginX = OUTER_PAD + BAND_PAD_X;
  const avail = Math.max(340, opts?.availableWidth ?? 1200);
  const cardsAreaW = Math.max(200, avail - 2 * OUTER_PAD - 2 * BAND_PAD_X);
  const maxPerRow = avail >= 1260 ? 5 : avail >= 980 ? 4 : avail >= 580 ? 3 : avail >= 428 ? 2 : 1;
  const rawCardW = Math.floor((cardsAreaW - (maxPerRow - 1) * gapX) / maxPerRow);
  const cardWidth = Math.max(60, Math.min(opts?.cardWidth ?? CODE_MAP_CARD_W, rawCardW));
  const bandW = cardsAreaW + 2 * BAND_PAD_X;

  const { sortedNodes, layers } = sortedNodesAndLayers(model);
  const byLayer = new Map<number, CodeMapNode[]>();
  for (const n of sortedNodes) {
    const list = byLayer.get(n.layer) ?? [];
    list.push(n);
    byLayer.set(n.layer, list);
  }

  const boxes: Record<string, CodeMapBox> = {};
  const bands: CodeMapLayerBand[] = [];
  let yCursor = opts?.padTop ?? 18;

  for (const layer of layers) {
    const list = byLayer.get(layer) ?? [];
    const bandY = yCursor;
    let cursor = bandY + BAND_HEADER_H + BAND_TOP_CORRIDOR;
    let lastRowBottom = cursor - BAND_TOP_CORRIDOR;

    for (let start = 0; start < list.length; start += maxPerRow) {
      const chunk = list.slice(start, start + maxPerRow);
      const chunkW = chunk.length * cardWidth + (chunk.length - 1) * gapX;
      const rowStartX = Math.round(marginX + (cardsAreaW - chunkW) / 2);
      chunk.forEach((node, k) => {
        boxes[node.id] = { x: rowStartX + k * (cardWidth + gapX), y: cursor, w: cardWidth, h: cardHeight };
      });
      lastRowBottom = cursor + cardHeight;
      cursor = lastRowBottom + ROW_CORRIDOR;
    }

    const bandBottom = lastRowBottom + ROW_CORRIDOR;
    bands.push({
      layer,
      x: OUTER_PAD,
      y: bandY,
      w: bandW,
      h: bandBottom - bandY,
      headerH: BAND_HEADER_H,
    });
    yCursor = bandBottom + LAYER_OUTER_GAP;
  }

  const width = OUTER_PAD * 2 + bandW;
  const lastBand = bands[bands.length - 1];
  const height = lastBand ? lastBand.y + lastBand.h + OUTER_PAD : (opts?.padTop ?? 18) + OUTER_PAD;

  const routes = routeCodeMapEdges(
    model.edges,
    { width, height, boxes },
    {
      cards: Object.entries(boxes).map(([id, box]) => ({ id, box })),
      pills: bands.map(headerPillBox),
    },
    "rows",
  );

  return {
    direction: "rows",
    width,
    height,
    columns: [],
    bands,
    boxes,
    routes,
  };
}

/**
 * Pure deterministic layered layout. Default `direction: "rows"` stacks topological layers
 * top-to-bottom inside full-width centered bands with centered card rows; `"columns"` places
 * layers left-to-right with vertically centered columns. Edges are routed with obstacle-avoiding A*.
 */
export function computeCodeMapLayout(
  model: { nodes: CodeMapNode[]; edges: CodeMapEdge[] },
  opts?: CodeMapLayoutOptions,
): CodeMapLayout {
  const layout = opts?.direction === "columns"
    ? computeColumnsLayout(model, opts)
    : computeRowsLayout(model, opts);
  layout.routes = labelCodeMapRoutes(layout.routes, model.edges, [
    ...Object.values(layout.boxes), ...layout.bands.map(headerPillBox),
  ]);

  // Include strokes, arrowheads and weight pills in the same drawable coordinate space.
  const margin = 12;
  let left = 0;
  let top = 0;
  let right = layout.width;
  let bottom = layout.height;
  for (const route of layout.routes) {
    for (const point of route.points) {
      left = Math.min(left, point.x - margin);
      top = Math.min(top, point.y - margin);
      right = Math.max(right, point.x + margin);
      bottom = Math.max(bottom, point.y + margin);
    }
    if (route.label) {
      const box = route.label.box;
      right = Math.max(right, box.x + box.w + margin);
      bottom = Math.max(bottom, box.y + box.h + margin);
    }
  }
  for (const box of [...Object.values(layout.boxes), ...layout.bands, ...layout.columns]) box.x -= left;
  for (const box of [...Object.values(layout.boxes), ...layout.bands]) box.y -= top;
  for (const route of layout.routes) {
    for (const point of route.points) {
      point.x -= left;
      point.y -= top;
    }
    if (route.label) {
      route.label.box.x -= left;
      route.label.box.y -= top;
      route.label.anchor.x -= left;
      route.label.anchor.y -= top;
    }
  }
  return { ...layout, width: Math.ceil(right - left), height: Math.ceil(bottom - top) };
}
