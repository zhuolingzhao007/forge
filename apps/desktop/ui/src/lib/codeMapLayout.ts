import type { CodeMapEdge, CodeMapNode } from "../api/generated";
import { routeCodeMapEdges } from "./codeMapRoute";

export const CODE_MAP_OTHER_ID = "__other__";
export const CODE_MAP_CARD_W = 212;
export const CODE_MAP_CARD_H = 112;

export type CodeMapDirection = "rows" | "columns";

export type CodeMapBox = { x: number; y: number; w: number; h: number };
export type CodeMapRoute = {
  edgeKey: string;
  from: string;
  to: string;
  kind: CodeMapEdge["kind"];
  points: { x: number; y: number }[];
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

function sortedNodesAndLayers(nodes: CodeMapNode[]) {
  const sortedNodes = [...nodes].sort(
    (a, b) => a.layer - b.layer || a.path.localeCompare(b.path) || a.id.localeCompare(b.id),
  );
  const layers = [...new Set(sortedNodes.map((n) => n.layer))].sort((a, b) => a - b);
  return { sortedNodes, layers };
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

  const { sortedNodes, layers } = sortedNodesAndLayers(model.nodes);
  const colIdxByLayer = new Map<number, number>();
  layers.forEach((l, i) => colIdxByLayer.set(l, i));

  const countByCol: number[] = layers.map(() => 0);
  for (const node of sortedNodes) countByCol[colIdxByLayer.get(node.layer) ?? 0] += 1;

  const maxRows = countByCol.reduce((m, n) => (n > m ? n : m), 0);
  const colContentH = maxRows > 0 ? maxRows * cardHeight + (maxRows - 1) * rowGap : 0;
  const availWidth = Math.max(0, opts?.availableWidth ?? 0);
  const naturalColumnsW = layers.length * cardWidth + Math.max(0, layers.length - 1) * columnGap;
  const startX = naturalColumnsW < availWidth ? Math.round((availWidth - naturalColumnsW) / 2) : padX;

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

const ROWS_CARD_H = 128;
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
  const cardHeight = Math.max(24, opts?.cardHeight ?? ROWS_CARD_H);
  const gapX = 40;
  const marginX = OUTER_PAD + BAND_PAD_X;
  const avail = Math.max(340, opts?.availableWidth ?? 1200);
  const cardsAreaW = Math.max(200, avail - 2 * OUTER_PAD - 2 * BAND_PAD_X);
  const maxPerRow = avail >= 1260 ? 5 : avail >= 980 ? 4 : avail >= 580 ? 3 : 2;
  const rawCardW = Math.floor((cardsAreaW - (maxPerRow - 1) * gapX) / maxPerRow);
  const cardWidth = Math.max(60, Math.min(opts?.cardWidth ?? CODE_MAP_CARD_W, rawCardW));
  const bandW = cardsAreaW + 2 * BAND_PAD_X;

  const { sortedNodes, layers } = sortedNodesAndLayers(model.nodes);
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
  return opts?.direction === "columns"
    ? computeColumnsLayout(model, opts)
    : computeRowsLayout(model, opts);
}
