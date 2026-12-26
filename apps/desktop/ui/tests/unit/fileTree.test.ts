import { describe, expect, test } from "nsh/test";
import { buildFileTree, defaultExpanded, visibleTreeRows, visibleTreeRowsWithGuides } from "../../src/lib/fileTree";

const PATHS = [
  "README.md",
  "src/store.ts",
  "src/components/Chat.tsx",
  "src/components/evolution/EvolutionView.tsx",
  "src/lib/models.ts",
  "docs/guide.md",
];

describe("fileTree", () => {
  test("buildFileTree nests paths, sorts folders before files and names the root", () => {
    const root = buildFileTree(PATHS, "Forge");
    expect(root.name).toBe("Forge");
    expect(root.path).toBe("");
    expect(root.dir).toBe(true);
    expect(root.children.map((c) => c.name)).toEqual(["docs", "src", "README.md"]);
    const src = root.children.find((c) => c.name === "src")!;
    expect(src.dir).toBe(true);
    expect(src.children.map((c) => c.name)).toEqual(["components", "lib", "store.ts"]);
    const components = src.children.find((c) => c.name === "components")!;
    expect(components.children.map((c) => c.name)).toEqual(["evolution", "Chat.tsx"]);
    const evolution = components.children.find((c) => c.name === "evolution")!;
    expect(evolution.children[0].path).toBe("src/components/evolution/EvolutionView.tsx");
  });

  test("buildFileTree strips leading ./ and / and skips empty paths", () => {
    const root = buildFileTree(["./src/a.ts", "/root.ts", "", "   "], "");
    expect(root.name).toBe("项目");
    expect(root.children.map((c) => c.name)).toContain("root.ts");
    expect(root.children.map((c) => c.name)).toContain("src");
    const src = root.children.find((c) => c.name === "src")!;
    expect(src.children[0].path).toBe("src/a.ts");
  });

  test("visibleTreeRows only descends into expanded folders", () => {
    const root = buildFileTree(PATHS, "Forge");
    expect(visibleTreeRows(root, {}).map((r) => r.node.name)).toEqual(["Forge"]);
    expect(visibleTreeRows(root, { "": true }).map((r) => r.node.name)).toEqual([
      "Forge",
      "docs",
      "src",
      "README.md",
    ]);
    const rows = visibleTreeRows(root, { "": true, src: true, "src/components": true });
    expect(rows.map((r) => `${r.depth}:${r.node.name}`)).toEqual([
      "0:Forge",
      "1:docs",
      "1:src",
      "2:components",
      "3:evolution",
      "3:Chat.tsx",
      "2:lib",
      "2:store.ts",
      "1:README.md",
    ]);
  });

  test("defaultExpanded expands folders above maxDepth and leaves deeper ones collapsed", () => {
    const root = buildFileTree(PATHS, "Forge");
    const expanded = defaultExpanded(root, 2);
    expect(expanded[""]).toBe(true);
    expect(expanded["src"]).toBe(true);
    expect(expanded["src/components"]).toBe(false);
    expect(expanded["src/components/evolution"]).toBe(false);
    expect(expanded["docs"]).toBe(true);
  });

  test("visibleTreeRowsWithGuides reports last-sibling and ancestor metadata for connectors", () => {
    const root = buildFileTree(PATHS, "Forge");
    const rows = visibleTreeRowsWithGuides(root, {
      "": true,
      src: true,
      "src/components": true,
      "src/components/evolution": true,
    });
    const pick = (name: string) => rows.find((r) => r.node.name === name)!;
    expect(pick("Forge").isLast).toBe(true);
    // Root children: docs, src, README.md
    expect(pick("docs").isLast).toBe(false);
    expect(pick("src").isLast).toBe(false);
    expect(pick("README.md").isLast).toBe(true);
    // Depth-2 children of src: components, lib, store.ts
    const components = pick("components");
    expect(components.isLast).toBe(false);
    expect(components.ancestorLast).toEqual([false]);
    expect(components.ancestorPaths).toEqual(["src"]);
    const store = pick("store.ts");
    expect(store.isLast).toBe(true);
    expect(store.ancestorLast).toEqual([false]);
    // Depth-4 leaf: ancestorLast tracks depth-1..depth-3 siblings; ancestorPaths tracks their paths
    const leaf = pick("EvolutionView.tsx");
    expect(leaf.depth).toBe(4);
    expect(leaf.isLast).toBe(true);
    expect(leaf.ancestorLast).toEqual([false, false, false]);
    expect(leaf.ancestorPaths).toEqual(["src", "src/components", "src/components/evolution"]);
  });
});
