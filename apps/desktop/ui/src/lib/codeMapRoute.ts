import type { CodeMapEdge } from "../api/generated";
import type { CodeMapBox, CodeMapRoute } from "./codeMapLayout";

export type RouteObstacles = {
  cards: { id: string; box: CodeMapBox }[];
  pills: CodeMapBox[];
};

class MinHeap {
  private items: { node: number; f: number; tie: number }[] = [];

  get size() {
    return this.items.length;
  }

  push(node: number, f: number, tie: number) {
    const arr = this.items;
    arr.push({ node, f, tie });
    let i = arr.length - 1;
    while (i > 0) {
      const p = (i - 1) >> 1;
      if (arr[p].f < arr[i].f || (arr[p].f === arr[i].f && arr[p].tie <= arr[i].tie)) break;
      [arr[p], arr[i]] = [arr[i], arr[p]];
      i = p;
    }
  }

  pop(): number {
    const arr = this.items;
    const top = arr[0];
    const last = arr.pop()!;
    if (arr.length > 0) {
      arr[0] = last;
      let i = 0;
      for (;;) {
        const l = i * 2 + 1;
        const r = l + 1;
        let best = i;
        if (l < arr.length && (arr[l].f < arr[best].f || (arr[l].f === arr[best].f && arr[l].tie < arr[best].tie))) best = l;
        if (r < arr.length && (arr[r].f < arr[best].f || (arr[r].f === arr[best].f && arr[r].tie < arr[best].tie))) best = r;
        if (best === i) break;
        [arr[best], arr[i]] = [arr[i], arr[best]];
        i = best;
      }
    }
    return top.node;
  }
}

const CARD_PAD = 7;
const PILL_PAD = 6;
const TURN_COST = 2.2;
const CROWD_COST = 0.32;

function segmentClear(p: { x: number; y: number }, q: { x: number; y: number }, obstacles: CodeMapBox[]): boolean {
  if (p.x !== q.x && p.y !== q.y) return false;
  for (const b of obstacles) {
    if (p.y === q.y) {
      if (p.y <= b.y || p.y >= b.y + b.h) continue;
      if (Math.max(Math.min(p.x, q.x), b.x) < Math.min(Math.max(p.x, q.x), b.x + b.w)) return false;
    } else if (p.x === q.x) {
      if (p.x <= b.x || p.x >= b.x + b.w) continue;
      if (Math.max(Math.min(p.y, q.y), b.y) < Math.min(Math.max(p.y, q.y), b.y + b.h)) return false;
    } else {
      return false;
    }
  }
  return true;
}

function expand(b: CodeMapBox, pad: number): CodeMapBox {
  return { x: b.x - pad, y: b.y - pad, w: b.w + 2 * pad, h: b.h + 2 * pad };
}

type Pt = { x: number; y: number };
type Snap = { idx: number; connector: Pt[] };

function buildConnector(pt: Pt, gp: Pt, obstacles: CodeMapBox[]): Pt[] | null {
  if (pt.x === gp.x || pt.y === gp.y) {
    return segmentClear(pt, gp, obstacles) ? [gp] : null;
  }
  const c1 = { x: gp.x, y: pt.y };
  const c2 = { x: pt.x, y: gp.y };
  if (segmentClear(pt, c1, obstacles) && segmentClear(c1, gp, obstacles)) return [c1, gp];
  if (segmentClear(pt, c2, obstacles) && segmentClear(c2, gp, obstacles)) return [c2, gp];
  return null;
}

/** Snap a card-boundary port to a nearby free grid node via a short orthogonal L-connector. */
function snapEndpoint(
  pt: Pt,
  preferredDir: number,
  cell: number,
  cols: number,
  rows: number,
  blocked: Uint8Array,
  obstacles: CodeMapBox[],
): Snap | null {
  const gx0 = Math.max(0, Math.min(cols - 1, Math.round(pt.x / cell)));
  const gy0 = Math.max(0, Math.min(rows - 1, Math.round(pt.y / cell)));
  const dirVec = [
    [1, 0],
    [0, 1],
    [-1, 0],
    [0, -1],
  ][preferredDir];

  for (let r = 0; r <= 10; r++) {
    let best: Snap | null = null;
    let bestScore = Infinity;
    for (let dy = -r; dy <= r; dy++) {
      for (let dx = -r; dx <= r; dx++) {
        if (Math.abs(dx) !== r && Math.abs(dy) !== r) continue;
        const ix = gx0 + dx;
        const iy = gy0 + dy;
        if (ix < 0 || iy < 0 || ix >= cols || iy >= rows) continue;
        const idx = iy * cols + ix;
        if (blocked[idx]) continue;
        const gp = { x: ix * cell, y: iy * cell };
        const conn = buildConnector(pt, gp, obstacles);
        if (!conn) continue;
        const first = conn[0];
        const stepX = Math.sign(first.x - pt.x);
        const stepY = Math.sign(first.y - pt.y);
        const dot = stepX * dirVec[0] + stepY * dirVec[1];
        const alignPenalty = dot < 0 ? cell * 3 : dot === 0 ? cell * 0.6 : 0;
        const len = Math.abs(gp.x - pt.x) + Math.abs(gp.y - pt.y);
        const score = len + alignPenalty;
        if (score < bestScore || (score === bestScore && (best === null || idx < best.idx))) {
          bestScore = score;
          best = { idx, connector: conn };
        }
      }
    }
    if (best) return best;
  }
  return null;
}

function simplify(points: { x: number; y: number }[]): { x: number; y: number }[] {
  const out: { x: number; y: number }[] = [];
  for (const p of points) {
    const n = out.length;
    if (n > 0 && out[n - 1].x === p.x && out[n - 1].y === p.y) continue;
    while (
      out.length >= 2 &&
      ((out[out.length - 2].x === out[out.length - 1].x && out[out.length - 1].x === p.x) ||
        (out[out.length - 2].y === out[out.length - 1].y && out[out.length - 1].y === p.y))
    ) {
      out.pop();
    }
    out.push({ x: p.x, y: p.y });
  }
  return out;
}

/**
 * Deterministic obstacle-avoiding orthogonal A* router on a coarse grid.
 * Every returned polyline is axis-aligned and verified clear of all cards and lane header pills.
 */
export function routeCodeMapEdges(
  edges: CodeMapEdge[],
  layout: { width: number; height: number; boxes: Record<string, CodeMapBox> },
  obstacles: RouteObstacles,
  direction: "rows" | "columns",
  cell = 20,
): CodeMapRoute[] {
  const sortedEdges = edges
    .filter((e) => layout.boxes[e.from] && layout.boxes[e.to] && e.from !== e.to)
    .slice()
    .sort((a, b) => `${a.from}->${a.to}:${a.kind}`.localeCompare(`${b.from}->${b.to}:${b.kind}`));

  const pillBoxes = obstacles.pills;

  const cols = Math.max(1, Math.ceil((layout.width + cell * 4) / cell));
  const rows = Math.max(1, Math.ceil((layout.height + cell * 4) / cell));
  const total = cols * rows;
  const blocked = new Uint8Array(total);

  const rasterize = (rects: CodeMapBox[]) => {
    for (const r of rects) {
      const x0 = Math.max(0, Math.floor(r.x / cell));
      const x1 = Math.min(cols - 1, Math.ceil((r.x + r.w) / cell));
      const y0 = Math.max(0, Math.floor(r.y / cell));
      const y1 = Math.min(rows - 1, Math.ceil((r.y + r.h) / cell));
      for (let iy = y0; iy <= y1; iy++) {
        for (let ix = x0; ix <= x1; ix++) {
          const cx0 = ix * cell;
          const cy0 = iy * cell;
          if (cx0 < r.x + r.w && cx0 + cell > r.x && cy0 < r.y + r.h && cy0 + cell > r.y) {
            blocked[iy * cols + ix] = 1;
          }
        }
      }
    }
  };
  rasterize([
    ...obstacles.cards.map((c) => expand(c.box, CARD_PAD)),
    ...pillBoxes.map((p) => expand(p, PILL_PAD)),
  ]);

  const exactObstacles = [...obstacles.cards.map((c) => c.box), ...pillBoxes];

  const crowd = new Float32Array(total);
  const gScore = new Float32Array(total);
  const closed = new Uint8Array(total);
  const cameFrom = new Int32Array(total);
  const cameDir = new Int8Array(total);

  const routeOne = (edge: CodeMapEdge): { x: number; y: number }[] => {
    const b = layout.boxes[edge.from];
    const t = layout.boxes[edge.to];
    let startPt: Pt;
    let endPt: Pt;
    let startDir: number; // 0 right, 1 down, 2 left, 3 up
    let endDir: number;

    if (direction === "rows") {
      if (b.y < t.y || (b.y === t.y && b.x <= t.x)) {
        startPt = { x: b.x + b.w / 2, y: b.y + b.h };
        endPt = { x: t.x + t.w / 2, y: t.y };
        startDir = 1;
        endDir = 3;
      } else {
        startPt = { x: b.x + b.w / 2, y: b.y };
        endPt = { x: t.x + t.w / 2, y: t.y + t.h };
        startDir = 3;
        endDir = 1;
      }
    } else {
      if (b.x < t.x || (b.x === t.x && b.y <= t.y)) {
        startPt = { x: b.x + b.w, y: b.y + b.h / 2 };
        endPt = { x: t.x, y: t.y + t.h / 2 };
        startDir = 0;
        endDir = 2;
      } else {
        startPt = { x: b.x, y: b.y + b.h / 2 };
        endPt = { x: t.x + t.w, y: t.y + t.h / 2 };
        startDir = 2;
        endDir = 0;
      }
    }

    const startSnap = snapEndpoint(startPt, startDir, cell, cols, rows, blocked, exactObstacles);
    const goalSnap = snapEndpoint(endPt, endDir, cell, cols, rows, blocked, exactObstacles);
    if (!startSnap || !goalSnap) return [];
    const start = startSnap.idx;
    const goal = goalSnap.idx;
    if (start === goal) {
      return segmentClear(startPt, endPt, exactObstacles) ? [startPt, endPt] : [startPt];
    }

    gScore.fill(Infinity);
    closed.fill(0);
    cameFrom.fill(-1);
    cameDir.fill(-1);

    const heap = new MinHeap();
    const gx = (n: number) => (n % cols) * cell;
    const gy = (n: number) => Math.floor(n / cols) * cell;
    const hFn = (n: number) => (Math.abs(gx(n) - gx(goal)) + Math.abs(gy(n) - gy(goal))) / cell;

    gScore[start] = 0;
    heap.push(start, hFn(start), start);

    const dirs = [
      [1, 0],
      [0, 1],
      [-1, 0],
      [0, -1],
    ];
    let found = false;
    let iter = 0;
    while (heap.size > 0 && iter++ < 60000) {
      const cur = heap.pop();
      if (cur === goal) {
        found = true;
        break;
      }
      if (closed[cur]) continue;
      closed[cur] = 1;
      const cx = cur % cols;
      const cy = Math.floor(cur / cols);
      const cd = cameDir[cur];

      for (let d = 0; d < 4; d++) {
        const nx = cx + dirs[d][0];
        const ny = cy + dirs[d][1];
        if (nx < 0 || ny < 0 || nx >= cols || ny >= rows) continue;
        const ni = ny * cols + nx;
        if (blocked[ni] || closed[ni]) continue;
        const turn = cd >= 0 && cd !== d ? TURN_COST : 0;
        const reverse = cd >= 0 && (cd + 2) % 4 === d ? 4 : 0;
        const stepCost = 1 + turn + reverse + crowd[ni] * CROWD_COST;
        const ng = gScore[cur] + stepCost;
        if (ng < gScore[ni]) {
          gScore[ni] = ng;
          cameFrom[ni] = cur;
          cameDir[ni] = d;
          const preferDown = direction === "rows" && d === 1 ? 0.01 : direction === "columns" && d === 0 ? 0.01 : 0;
          heap.push(ni, ng + hFn(ni) - preferDown, ni);
        }
      }
    }

    if (!found) {
      return [];
    }

    const rev: { x: number; y: number }[] = [];
    for (let n = goal; n !== -1 && n !== start; n = cameFrom[n]) rev.push({ x: gx(n), y: gy(n) });
    rev.push({ x: gx(start), y: gy(start) });
    rev.reverse();

    const tailConn = [...goalSnap.connector].reverse().slice(1);
    const full = simplify([startPt, ...startSnap.connector, ...rev, ...tailConn, endPt]);
    for (let i = 0; i < full.length - 1; i++) {
      if (!segmentClear(full[i], full[i + 1], exactObstacles)) {
        return [];
      }
    }

    for (let i = 0; i < full.length - 1; i++) {
      const p = full[i];
      const q = full[i + 1];
      const x0 = Math.min(p.x, q.x);
      const x1 = Math.max(p.x, q.x);
      const y0 = Math.min(p.y, q.y);
      const y1 = Math.max(p.y, q.y);
      for (let iy = Math.floor(y0 / cell); iy <= Math.ceil(y1 / cell); iy++) {
        for (let ix = Math.floor(x0 / cell); ix <= Math.ceil(x1 / cell); ix++) {
          if (ix >= 0 && iy >= 0 && ix < cols && iy < rows) crowd[iy * cols + ix] += 1;
        }
      }
    }
    return full;
  };

  const out: CodeMapRoute[] = [];
  for (const edge of sortedEdges) {
    const pts = routeOne(edge);
    if (pts.length >= 2) {
      out.push({
        edgeKey: `${edge.from}->${edge.to}:${edge.kind}`,
        from: edge.from,
        to: edge.to,
        kind: edge.kind,
        points: pts,
      });
    }
  }
  return out;
}
