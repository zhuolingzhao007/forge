import { describe, expect, test } from "nsh/test";
import type { CodeMapEdge, CodeMapNode } from "../../src/api/generated";
import {
  computeCodeMapLayout,
  headerPillBox,
  type CodeMapBox,
  type CodeMapLayout,
} from "../../src/lib/codeMapLayout";
import { alphaHex, mixHex } from "../../src/lib/codeMapPalette";
import { mapViewportOrigin, zoomMapAround } from "../../src/lib/codeMapViewport";

function makeNode(id: string, layer: number, path = `${id}.ts`): CodeMapNode {
  return {
    id,
    kind: "module",
    label: id,
    path,
    summary: null,
    summary_source: null,
    layer,
    file_count: 2,
    test_file_count: 0,
    cyclic: false,
    top_files: [],
    external_deps: [],
    commands: [],
  };
}

function makeEdge(from: string, to: string, kind: CodeMapEdge["kind"] = "import"): CodeMapEdge {
  return { from, to, kind, weight: 1 };
}

function boxesDisjoint(a: CodeMapBox, b: CodeMapBox): boolean {
  return a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
}

function segmentEntersInterior(p: { x: number; y: number }, q: { x: number; y: number }, b: CodeMapBox): boolean {
  const eps = 1e-6;
  if (p.x === q.x && p.y === q.y) return false;
  if (p.y === q.y) {
    return (
      p.y > b.y + eps &&
      p.y < b.y + b.h - eps &&
      Math.min(p.x, q.x) < b.x + b.w - eps &&
      Math.max(p.x, q.x) > b.x + eps
    );
  }
  if (p.x === q.x) {
    return (
      p.x > b.x + eps &&
      p.x < b.x + b.w - eps &&
      Math.min(p.y, q.y) < b.y + b.h - eps &&
      Math.max(p.y, q.y) > b.y + eps
    );
  }
  return true;
}

function expectRoutesAvoidCardsAndHeaders(
  layout: CodeMapLayout,
  nodes: CodeMapNode[],
  expectedKeys: string[],
) {
  const keys = layout.routes.map((r) => r.edgeKey).sort();
  expect(keys).toEqual(expectedKeys.slice().sort());
  expect(new Set(layout.routes.map((r) => r.edgeKey)).size).toBe(layout.routes.length);

  const boxes = Object.values(layout.boxes);
  const headerPills: CodeMapBox[] = layout.bands.map(headerPillBox);
  expect(boxes.length).toBe(nodes.length);
  for (const route of layout.routes) {
    expect(route.edgeKey).toBe(`${route.from}->${route.to}:${route.kind}`);
    expect(layout.boxes[route.from] !== undefined).toBe(true);
    expect(layout.boxes[route.to] !== undefined).toBe(true);
    expect(route.from).not.toBe(route.to);
    expect(route.points.length >= 2).toBe(true);
    for (let i = 1; i < route.points.length; i++) {
      const p = route.points[i - 1];
      const q = route.points[i];
      expect(p.x === q.x || p.y === q.y).toBe(true);
      for (const box of [...boxes, ...headerPills]) {
        expect(segmentEntersInterior(p, q, box)).toBe(false);
      }
    }
  }
}

describe("computeCodeMapLayout", () => {
  test("AC-11 columns mode places one box per node and orders columns left to right", () => {
    const nodes = [
      makeNode("z-0", 0, "z.ts"),
      makeNode("a-2", 2, "a2.ts"),
      makeNode("m-1a", 1, "m1a.ts"),
      makeNode("b-0", 0, "b.ts"),
      makeNode("m-1b", 1, "m1b.ts"),
      makeNode("c-2", 2, "c2.ts"),
      makeNode("d-0", 0, "d.ts"),
    ];
    const edges = [
      makeEdge("z-0", "m-1a"),
      makeEdge("m-1a", "a-2"),
      makeEdge("b-0", "m-1b", "bridge"),
      makeEdge("m-1b", "c-2"),
    ];
    const layout = computeCodeMapLayout({ nodes, edges }, { direction: "columns" });

    expect(Object.keys(layout.boxes).sort()).toEqual(nodes.map((n) => n.id).sort());
    for (let i = 0; i < nodes.length; i++) {
      for (let j = i + 1; j < nodes.length; j++) {
        expect(boxesDisjoint(layout.boxes[nodes[i].id], layout.boxes[nodes[j].id])).toBe(true);
      }
    }

    const layers = layout.columns.map((c) => c.layer);
    expect(layers).toEqual([0, 1, 2]);
    for (let i = 1; i < layout.columns.length; i++) {
      expect(layout.columns[i].x > layout.columns[i - 1].x).toBe(true);
    }
    for (const n of nodes) {
      const col = layout.columns.find((c) => c.layer === n.layer)!;
      expect(layout.boxes[n.id].x).toBe(col.x);
    }
  });

  test("AC-11 layout and routes are deterministic for identical nodes and permuted inputs", () => {
    const nodes = [
      makeNode("n3", 2, "c.ts"),
      makeNode("n1", 0, "b.ts"),
      makeNode("n2", 1, "a.ts"),
      makeNode("n0", 0, "a.ts"),
      makeNode("n4", 1, "z.ts"),
    ];
    const edges = [
      makeEdge("n1", "n2", "import"),
      makeEdge("n0", "n2", "bridge"),
      makeEdge("n2", "n3", "import"),
      makeEdge("n0", "n4", "import"),
    ];
    for (const direction of ["rows", "columns"] as const) {
      const model = { nodes, edges };
      const opts = { direction, availableWidth: 900 };
      const first = computeCodeMapLayout(model, opts);
      const second = computeCodeMapLayout(model, opts);
      const cloned = JSON.parse(JSON.stringify(model)) as typeof model;
      cloned.nodes = [...cloned.nodes].reverse();
      cloned.edges = [...cloned.edges].reverse();

      expect(first).toEqual(second);
      expect(first).toEqual(computeCodeMapLayout(cloned, opts));
      expect(Object.keys(first.boxes).length).toBe(nodes.length);
      expect(first.routes.length).toBe(edges.length);
    }
  });

  test("AC-11 routes avoid card interiors and header pills in both directions", () => {
    const nodes = [
      makeNode("n0a", 0, "n0a.ts"),
      makeNode("n0b", 0, "n0b.ts"),
      makeNode("n1a", 1, "n1a.ts"),
      makeNode("n1b", 1, "n1b.ts"),
      makeNode("n2", 2, "n2.ts"),
    ];
    const edges = [
      makeEdge("n0a", "n1a", "import"),
      makeEdge("n0b", "n1b", "bridge"),
      makeEdge("n1a", "n2", "import"),
      makeEdge("n0a", "n0b", "import"),
      makeEdge("n1a", "n1b", "import"),
      makeEdge("n1a", "n1a", "import"),
      makeEdge("n1a", "missing-target", "import"),
      makeEdge("missing-source", "n2", "import"),
    ];
    const expected = [
      "n0a->n1a:import",
      "n0b->n1b:bridge",
      "n1a->n2:import",
      "n0a->n0b:import",
      "n1a->n1b:import",
    ];
    for (const direction of ["rows", "columns"] as const) {
      for (const availableWidth of [648, 900, 1280]) {
        expectRoutesAvoidCardsAndHeaders(
          computeCodeMapLayout({ nodes, edges }, { direction, availableWidth }),
          nodes,
          expected,
        );
      }
    }
  });

  test("rows is default, stacks layer bands top-down, and fits availableWidth", () => {
    const nodes = [
      ...Array.from({ length: 4 }, (_, k) => makeNode(`l0-${k}`, 0)),
      ...Array.from({ length: 4 }, (_, k) => makeNode(`l1-${k}`, 1)),
      ...Array.from({ length: 4 }, (_, k) => makeNode(`l2-${k}`, 2)),
    ];
    const model = { nodes, edges: [makeEdge("l0-0", "l1-1"), makeEdge("l1-2", "l2-0")] };
    expect(computeCodeMapLayout(model).direction).toBe("rows");

    for (const avail of [648, 900, 1200]) {
      const layout = computeCodeMapLayout(model, { availableWidth: avail });
      expect(layout.width <= avail).toBe(true);
      expect(layout.bands.map((b) => b.layer)).toEqual([0, 1, 2]);
      expect(layout.bands[1].y > layout.bands[0].y + layout.bands[0].h).toBe(true);
      const all = Object.values(layout.boxes);
      for (let i = 0; i < all.length; i++) {
        for (let j = i + 1; j < all.length; j++) {
          expect(boxesDisjoint(all[i], all[j])).toBe(true);
        }
      }
    }
  });
});

describe("layout centering and viewport zoom", () => {
  test("rows centers each row of cards inside its band and bands within layout width", () => {
    const nodes = [
      makeNode("only-root", 0),
      makeNode("l1-a", 1),
      makeNode("l1-b", 1),
      makeNode("l1-c", 1),
      makeNode("l2-a", 2),
      makeNode("l2-b", 2),
      makeNode("l2-c", 2),
      makeNode("l2-d", 2),
      makeNode("l2-e", 2),
    ];
    for (const avail of [680, 1100, 1400]) {
      const layout = computeCodeMapLayout({ nodes, edges: [] }, { availableWidth: avail });
      for (const band of layout.bands) {
        expect(Math.abs(band.x + band.w / 2 - layout.width / 2)).toBeLessThanOrEqual(1);
        const inBand = Object.values(layout.boxes).filter(
          (b) => b.y >= band.y && b.y + b.h <= band.y + band.h,
        );
        for (const top of [...new Set(inBand.map((b) => b.y))]) {
          const row = inBand.filter((b) => b.y === top);
          const mid = (Math.min(...row.map((b) => b.x)) + Math.max(...row.map((b) => b.x + b.w))) / 2;
          expect(Math.abs(mid - (band.x + band.w / 2))).toBeLessThanOrEqual(1);
        }
      }
    }
  });

  test("zoom around a viewport anchor preserves the world point under it and centers small content", () => {
    const cur = { zoom: 1, panX: 120, panY: 80 };
    const origin0 = mapViewportOrigin(2000, 3000, 800, 600, cur);
    const wx = (350 - origin0.left) / cur.zoom;
    const wy = (260 - origin0.top) / cur.zoom;
    const next = zoomMapAround(cur, 1.6, 350, 260, 2000, 3000, 800, 600);
    expect(next.zoom).toBe(1.6);
    const origin1 = mapViewportOrigin(2000, 3000, 800, 600, next);
    expect(wx * next.zoom + origin1.left).toBeCloseTo(350, 5);
    expect(wy * next.zoom + origin1.top).toBeCloseTo(260, 5);

    const centered = mapViewportOrigin(400, 300, 1000, 800, { zoom: 1, panX: 999, panY: 999 });
    expect(centered).toEqual({ left: 300, top: 250 });
  });
});

describe("codeMapPalette color derivations", () => {
  test("mixHex blends hex endpoints and alphaHex clamps opacity", () => {
    expect(mixHex("#000000", "#ffffff", 0)).toBe("#000000");
    expect(mixHex("#000000", "#ffffff", 1)).toBe("#ffffff");
    expect(mixHex("#000000", "#ffffff", 0.5)).toBe("#808080");
    expect(mixHex("#abc", "#000000", 1)).toBe("#000000");
    expect(alphaHex("#8c2b56", 0.5)).toBe("rgba(140, 43, 86, 0.500)");
    expect(alphaHex("#8c2b56", 5)).toBe("rgba(140, 43, 86, 1.000)");
  });
});
