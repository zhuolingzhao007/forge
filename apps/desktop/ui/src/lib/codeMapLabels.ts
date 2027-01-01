import type { CodeMapEdge } from "../api/generated";
import type { CodeMapBox, CodeMapRoute } from "./codeMapLayout";

type Point = { x: number; y: number };

function overlaps(a: CodeMapBox, b: CodeMapBox): boolean {
  const gap = 4;
  return a.x < b.x + b.w + gap && a.x + a.w + gap > b.x &&
    a.y < b.y + b.h + gap && a.y + a.h + gap > b.y;
}

/** Reserve labels on free route segments before falling back to a nearby callout. */
export function labelCodeMapRoutes(
  routes: CodeMapRoute[],
  edges: CodeMapEdge[],
  obstacles: CodeMapBox[],
): CodeMapRoute[] {
  const weights = new Map(edges.map((edge) => [edge.from + "->" + edge.to + ":" + edge.kind, edge.weight]));
  const occupied = [...obstacles];
  return routes.map((route) => {
    const weight = weights.get(route.edgeKey) ?? 0;
    if (weight <= 1) return route;
    const text = String(weight);
    // 10px semibold numeric glyphs fit within 7px each on the native system font.
    const w = Math.max(20, text.length * 7 + 12);
    const h = 17;
    const segments = route.points.slice(1).map((end, index) => {
      const start = route.points[index];
      return { start, end, length: Math.abs(end.x - start.x) + Math.abs(end.y - start.y) };
    }).sort((a, b) => b.length - a.length);
    const available = (box: CodeMapBox) =>
      box.x >= 8 && box.y >= 8 && occupied.every((other) => !overlaps(box, other));
    const boxAt = (point: Point): CodeMapBox => ({ x: point.x - w / 2, y: point.y - h / 2, w, h });
    let anchor: Point | undefined;
    let box: CodeMapBox | undefined;

    for (const segment of segments) {
      const horizontal = segment.start.y === segment.end.y;
      const span = horizontal ? w : h;
      const room = (segment.length - span) / 2 - 8;
      if (room < 0) continue;
      const offsets = [0];
      for (let offset = span + 8; offset <= room; offset += span + 8) offsets.push(offset, -offset);
      for (const offset of offsets) {
        const point = {
          x: (segment.start.x + segment.end.x) / 2 + (horizontal ? offset : 0),
          y: (segment.start.y + segment.end.y) / 2 + (horizontal ? 0 : offset),
        };
        const candidate = boxAt(point);
        if (!available(candidate)) continue;
        anchor = point;
        box = candidate;
        break;
      }
      if (box) break;
    }

    if (!box || !anchor) {
      const longest = segments[0];
      anchor = {
        x: (longest.start.x + longest.end.x) / 2,
        y: (longest.start.y + longest.end.y) / 2,
      };
      // Finite obstacles leave a free position along at least one of these rays.
      for (let distance = 24; !box; distance += 24) {
        for (const [dx, dy] of [[distance, 0], [-distance, 0], [0, distance], [0, -distance]]) {
          const candidate = boxAt({ x: anchor.x + dx, y: anchor.y + dy });
          if (available(candidate)) {
            box = candidate;
            break;
          }
        }
      }
    }
    occupied.push(box);
    return { ...route, label: { text, box, anchor } };
  });
}
