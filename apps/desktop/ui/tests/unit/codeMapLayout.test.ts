import { describe, expect, test } from "nsh/test";
import type { CodeMapEdge, CodeMapNode } from "../../src/api/generated";
import { computeCodeMapLayout, type CodeMapBox } from "../../src/lib/codeMapLayout";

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

describe("computeCodeMapLayout", () => {
  test("AC-11 places one non-overlapping box per node and orders columns by layer", () => {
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
    const layout = computeCodeMapLayout({ nodes, edges });

    expect(Object.keys(layout.boxes).sort()).toEqual(nodes.map((n) => n.id).sort());
    for (const n of nodes) expect(layout.boxes[n.id] !== undefined).toBe(true);

    for (let i = 0; i < nodes.length; i++) {
      for (let j = i + 1; j < nodes.length; j++) {
        const bi = layout.boxes[nodes[i].id];
        const bj = layout.boxes[nodes[j].id];
        expect(boxesDisjoint(bi, bj)).toBe(true);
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

  test("AC-11 layout and routes are deterministic for identical nodes and permuted edges", () => {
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
    const model = { nodes, edges };
    const first = computeCodeMapLayout(model);
    const second = computeCodeMapLayout(model);
    const cloned = JSON.parse(JSON.stringify(model)) as typeof model;
    cloned.edges = [...cloned.edges].reverse();
    const permuted = computeCodeMapLayout(cloned);

    expect(first).toEqual(second);
    expect(first).toEqual(permuted);
    // Positive control that the compared layout is not trivially empty.
    expect(Object.keys(first.boxes).length).toBe(nodes.length);
    expect(first.routes.length).toBe(edges.length);
  });

  test("AC-11 routes only cross-layer edges orthogonally without crossing card interiors", () => {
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
    const layout = computeCodeMapLayout({ nodes, edges });
    const keys = layout.routes.map((r) => r.edgeKey).sort();

    expect(keys).toEqual(["n0a->n1a:import", "n0b->n1b:bridge", "n1a->n2:import"].sort());
    expect(new Set(layout.routes.map((r) => r.edgeKey)).size).toBe(layout.routes.length);

    const boxes = Object.values(layout.boxes);
    expect(boxes.length).toBe(nodes.length);
    for (const route of layout.routes) {
      expect(route.edgeKey).toBe(`${route.from}->${route.to}:${route.kind}`);
      expect(layout.boxes[route.from] !== undefined).toBe(true);
      expect(layout.boxes[route.to] !== undefined).toBe(true);
      expect(route.from).not.toBe(route.to);
      expect(nodes.find((n) => n.id === route.from)!.layer).not.toBe(
        nodes.find((n) => n.id === route.to)!.layer,
      );
      expect(route.points.length >= 2).toBe(true);
      for (let i = 1; i < route.points.length; i++) {
        const p = route.points[i - 1];
        const q = route.points[i];
        expect(p.x === q.x || p.y === q.y).toBe(true);
        for (const box of boxes) {
          expect(segmentEntersInterior(p, q, box)).toBe(false);
        }
      }
    }
  });
});
