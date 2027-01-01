import { expect, type App, type LayoutTreeNode } from "nsh/test";

export function descendants(nodes: LayoutTreeNode[]): LayoutTreeNode[] {
  return nodes.flatMap((node) => [node, ...descendants(node.children)]);
}

export function layoutNode(app: App, testID: string): LayoutTreeNode {
  const node = descendants(app.layoutTree()).find((item) => item.testID === testID && !item.hidden);
  if (!node) throw new Error("Missing visible layout node " + testID);
  return node;
}

export function expectInside(inner: LayoutTreeNode, outer: LayoutTreeNode): void {
  const tolerance = 1;
  expect(inner.frame.width).toBeGreaterThan(0);
  expect(inner.frame.height).toBeGreaterThan(0);
  expect(inner.frame.x).toBeGreaterThanOrEqual(outer.frame.x - tolerance);
  expect(inner.frame.y).toBeGreaterThanOrEqual(outer.frame.y - tolerance);
  expect(inner.frame.x + inner.frame.width).toBeLessThanOrEqual(outer.frame.x + outer.frame.width + tolerance);
  expect(inner.frame.y + inner.frame.height).toBeLessThanOrEqual(outer.frame.y + outer.frame.height + tolerance);
  expect(inner.clipped).toBe(false);
}

export function expectInputHeight(app: App, testID: string): void {
  const host = layoutNode(app, testID);
  const input = descendants([host]).find((node) => node.type === "input" && !node.hidden);
  expect(input).toBeDefined();
  expect(input!.frame.height).toBeGreaterThanOrEqual(30);
  expect(input!.clipped).toBe(false);
}

export async function withLayoutDiagnostics(app: App, label: string, run: () => Promise<void>): Promise<void> {
  try {
    await run();
  } catch (error) {
    throw new Error(label + "\n" + String(error) + "\nLayout tree\n" + JSON.stringify(app.layoutTree(), null, 2));
  }
}
