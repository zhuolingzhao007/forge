import { open, type LayoutTreeNode } from "nsh/test";
import { describe, expect, test } from "nsh/test";

interface FoundNode {
  node: LayoutTreeNode;
  ancestors: LayoutTreeNode[];
}

function walkAll(nodes: LayoutTreeNode[], ancestors: LayoutTreeNode[] = []): FoundNode[] {
  const out: FoundNode[] = [];
  for (const node of nodes) {
    out.push({ node, ancestors });
    out.push(...walkAll(node.children, [...ancestors, node]));
  }
  return out;
}

function inputHeightUnder(tree: LayoutTreeNode[], testID: string): number | null {
  const host = walkAll(tree).find(({ node }) => node.testID === testID);
  if (!host) return null;
  const input = walkAll([host.node]).map((f) => f.node).find((n) => n.type === "input" && !n.hidden)
    ?? (host.node.type === "input" ? host.node : undefined);
  return input ? input.frame.height : host.node.frame.height;
}

function measurePopup(tree: LayoutTreeNode[]) {
  const target = walkAll(tree).find(({ node }) => node.testID === "choice-popover-footer-note")?.node;
  expect(target).toBeDefined();
  const ancestors = walkAll(tree).find(({ node }) => node.testID === "choice-popover-footer-note")!.ancestors;
  const popupViews = ancestors.filter((a) => a.type === "view" && a.frame.width >= 280 && a.frame.width <= 340);
  expect(popupViews.length).toBeGreaterThan(0);
  // Compare against the outer bordered popup frame (popupViews[0]) so content must stay inside its border.
  const outerColumn = popupViews[0]!;
  const targetBottom = target!.frame.y + target!.frame.height;
  const columnBottom = outerColumn.frame.y + outerColumn.frame.height;
  const listScrolls = walkAll([outerColumn]).map((f) => f.node).filter((n) => n.type === "scroll" && !n.hidden && n.frame.width >= 280);
  return { note: target!, targetBottom, columnBottom, listScroll: listScrolls[0] };
}

describe("popover layout resilience", () => {
  test("PL-1 absorbs height deficit in the scrollable list so search input and multi-line footer stay intact", async () => {
    const app = await open("../fixtures/popoverLayout.tsx", { platform: "macos", width: 1000, height: 380 });
    await app.waitFor("id:choice-popover-footer-note", { timeout: 3000 });
    await new Promise((r) => setTimeout(r, 300));

    const tree = app.layoutTree();
    const { note, targetBottom, columnBottom, listScroll } = measurePopup(tree);
    const searchHeight = inputHeightUnder(tree, "model-search");

    expect(listScroll).toBeDefined();
    // Footer note really wraps onto multiple lines in deterministic test metrics (3+ lines x 16pt).
    expect(note.frame.height).toBeGreaterThanOrEqual(32);
    // Footer note and its box bottom stay inside the constrained popup frame, never cut off at the bottom edge.
    expect(targetBottom).toBeLessThanOrEqual(columnBottom + 0.5);
    expect(note.clipped).toBe(false);
    // The deficit is absorbed by shrinking the scroll list below its 280pt max height.
    expect(listScroll!.frame.height).toBeLessThan(280);
    // NativeInput keeps a standard control height instead of bare 18pt text-line height.
    expect(searchHeight).not.toBeNull();
    expect(searchHeight!).toBeGreaterThanOrEqual(30);
  });
});
