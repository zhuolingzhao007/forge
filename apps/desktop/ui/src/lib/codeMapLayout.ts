import type { CodeMapEdge, CodeMapNode } from "../api/generated";

export const CODE_MAP_OTHER_ID = "__other__";
export const CODE_MAP_CARD_W = 212;
export const CODE_MAP_CARD_H = 112;

export type CodeMapBox = { x: number; y: number; w: number; h: number };
export type CodeMapRoute = {
  edgeKey: string;
  from: string;
  to: string;
  kind: CodeMapEdge["kind"];
  points: { x: number; y: number }[];
};
export type CodeMapColumn = { layer: number; x: number; w: number };
export type CodeMapLayout = {
  width: number;
  height: number;
  columns: CodeMapColumn[];
  boxes: Record<string, CodeMapBox>;
  routes: CodeMapRoute[];
};

function pushPoint(points: { x: number; y: number }[], x: number, y: number) {
  const last = points[points.length - 1];
  if (last && last.x === x && last.y === y) return;
  points.push({ x, y });
}

/**
 * Deterministic, selection-independent layered layout.
 * Columns follow ascending `layer` (left to right); nodes inside a layer are ordered by `(path, id)`.
 * Every column uses the same global row grid so horizontal corridors between rows are free of cards
 * across the entire canvas. Cross-column routes are orthogonal polylines through open gap strips and
 * row corridors (`edgeKey` = `${from}->${to}:${kind}`), never crossing any card interior.
 * Self-loop, missing-endpoint and same-column edges are omitted from `routes`.
 */
export function computeCodeMapLayout(
  model: { nodes: CodeMapNode[]; edges: CodeMapEdge[] },
  opts?: {
    cardWidth?: number;
    cardHeight?: number;
    columnGap?: number;
    rowGap?: number;
    padX?: number;
    padTop?: number;
  },
): CodeMapLayout {
  const cardWidth = Math.max(40, opts?.cardWidth ?? CODE_MAP_CARD_W);
  const cardHeight = Math.max(24, opts?.cardHeight ?? CODE_MAP_CARD_H);
  const columnGap = Math.max(24, opts?.columnGap ?? 64);
  const rowGap = Math.max(24, opts?.rowGap ?? 48);
  const padX = Math.max(0, opts?.padX ?? 24);
  const padTop = Math.max(0, opts?.padTop ?? 24);
  const pitchY = cardHeight + rowGap;

  const sortedNodes = [...model.nodes].sort(
    (a, b) => a.layer - b.layer || a.path.localeCompare(b.path) || a.id.localeCompare(b.id),
  );
  const layers = [...new Set(sortedNodes.map((n) => n.layer))].sort((a, b) => a - b);
  const columns: CodeMapColumn[] = layers.map((layer, i) => ({
    layer,
    x: padX + i * (cardWidth + columnGap),
    w: cardWidth,
  }));
  const colIndexOfLayer = new Map<number, number>();
  columns.forEach((c, i) => colIndexOfLayer.set(c.layer, i));

  const boxes: Record<string, CodeMapBox> = {};
  const colIdxOfNode: Record<string, number> = {};
  const rowOfNode: Record<string, number> = {};
  const rowCursor: Record<number, number> = {};
  let maxRows = 0;

  for (const node of sortedNodes) {
    const colIdx = colIndexOfLayer.get(node.layer) ?? 0;
    const row = rowCursor[colIdx] ?? 0;
    rowCursor[colIdx] = row + 1;
    if (row + 1 > maxRows) maxRows = row + 1;
    boxes[node.id] = {
      x: columns[colIdx].x,
      y: padTop + row * pitchY,
      w: cardWidth,
      h: cardHeight,
    };
    colIdxOfNode[node.id] = colIdx;
    rowOfNode[node.id] = row;
  }

  const width = columns.length ? columns[columns.length - 1].x + cardWidth + padX : 0;
  const height = maxRows > 0 ? padTop + maxRows * cardHeight + (maxRows - 1) * rowGap + padTop : padTop * 2;

  const filtered = model.edges
    .filter((e) => {
      const b = boxes[e.from];
      const t = boxes[e.to];
      if (!b || !t || e.from === e.to) return false;
      return colIdxOfNode[e.from] !== colIdxOfNode[e.to];
    })
    .map((e) => ({
      edge: e,
      edgeKey: `${e.from}->${e.to}:${e.kind}`,
    }))
    .sort((a, b) => a.edgeKey.localeCompare(b.edgeKey));

  const corridorUseCount = new Map<number, number>();
  const maxLaneOffset = Math.max(0, rowGap / 2 - 4);
  const routes: CodeMapRoute[] = [];

  for (const { edge, edgeKey } of filtered) {
    const b = boxes[edge.from];
    const t = boxes[edge.to];
    const srcCol = colIdxOfNode[edge.from];
    const dstCol = colIdxOfNode[edge.to];
    const points: { x: number; y: number }[] = [];

    if (srcCol < dstCol) {
      const y1 = b.y + b.h / 2;
      const y2 = t.y + t.h / 2;
      if (dstCol === srcCol + 1) {
        const midX = (b.x + b.w + t.x) / 2;
        pushPoint(points, b.x + b.w, y1);
        pushPoint(points, midX, y1);
        pushPoint(points, midX, y2);
        pushPoint(points, t.x, y2);
      } else {
        const band = Math.max(rowOfNode[edge.from], rowOfNode[edge.to]);
        const used = corridorUseCount.get(band) ?? 0;
        corridorUseCount.set(band, used + 1);
        const lane = used % 7;
        const laneOffset = maxLaneOffset === 0 ? 0 : ((lane - 3) / 3) * maxLaneOffset;
        const corridorY = padTop + (band + 1) * pitchY - rowGap / 2 + laneOffset;
        const srcGapX = b.x + b.w + columnGap * 0.25;
        const dstGapX = t.x - columnGap * 0.25;
        pushPoint(points, b.x + b.w, y1);
        pushPoint(points, srcGapX, y1);
        pushPoint(points, srcGapX, corridorY);
        pushPoint(points, dstGapX, corridorY);
        pushPoint(points, dstGapX, y2);
        pushPoint(points, t.x, y2);
      }
    } else {
      // Backward cross-layer edge: exit source left gap, travel via corridor, enter target right gap.
      const y1 = b.y + b.h / 2;
      const y2 = t.y + t.h / 2;
      const band = Math.max(rowOfNode[edge.from], rowOfNode[edge.to]);
      const used = corridorUseCount.get(band) ?? 0;
      corridorUseCount.set(band, used + 1);
      const lane = used % 7;
      const laneOffset = maxLaneOffset === 0 ? 0 : ((lane - 3) / 3) * maxLaneOffset;
      const corridorY = padTop + (band + 1) * pitchY - rowGap / 2 + laneOffset;
      const srcGapX = b.x - columnGap * 0.25;
      const dstGapX = t.x + t.w + columnGap * 0.25;
      pushPoint(points, b.x, y1);
      pushPoint(points, srcGapX, y1);
      pushPoint(points, srcGapX, corridorY);
      pushPoint(points, dstGapX, corridorY);
      pushPoint(points, dstGapX, y2);
      pushPoint(points, t.x + t.w, y2);
    }

    routes.push({ edgeKey, from: edge.from, to: edge.to, kind: edge.kind, points });
  }

  return { width, height, columns, boxes, routes };
}
