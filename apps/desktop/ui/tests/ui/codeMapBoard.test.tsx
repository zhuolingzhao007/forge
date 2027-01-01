import { expect, open, test, type App } from "nsh/test";
import { fitMapZoom } from "../../src/lib/codeMapViewport";

function expectCompleteCard(app: App, id: string) {
  const card = app.layout("id:code-map-card-" + id)!;
  const summary = app.layout("id:code-map-summary-" + id)!;
  const divider = app.layout("id:code-map-divider-" + id)!;
  const footer = app.layout("id:code-map-footer-" + id)!;
  const drill = app.layout("id:code-map-drill-" + id)!;
  expect(summary.height).toBe(30);
  expect(summary.y + summary.height).toBeLessThanOrEqual(divider.y);
  expect(divider.y + divider.height).toBeLessThanOrEqual(footer.y);
  expect(footer.y + footer.height).toBeLessThanOrEqual(card.y + card.height);
  expect(drill.y).toBeGreaterThanOrEqual(footer.y);
  expect(drill.y + drill.height).toBeLessThanOrEqual(footer.y + footer.height);
}

test("cards preserve both summary lines and footer before and after selection in row and column layouts", async () => {
  const app = await open("../fixtures/codeMapBoard.tsx", { width: 1100, height: 1050, platform: "macos" });
  await app.waitFor("id:code-map-node-desktop");
  for (const columns of [false, true]) {
    if (columns) await app.press("id:code-map-toggle-direction");
    expectCompleteCard(app, "desktop");
    await app.press("id:code-map-node-desktop");
    expect(app.texts("id:fixture-selection")).toEqual(["desktop"]);
    expectCompleteCard(app, "desktop");
    await app.press("id:code-map-drill-desktop");
    expect(app.texts("id:fixture-drilled")).toEqual(["src/desktop"]);
  }
  const light = app.viewStyle("id:code-map-card-desktop")!.backgroundColor;
  await app.press("id:fixture-theme");
  expect(app.viewStyle("id:code-map-card-desktop")!.backgroundColor).not.toBe(light);
  expectCompleteCard(app, "desktop");
});

test("eight columns fit a narrow viewport with accurate selection, drill-down and zoom controls", async () => {
  const app = await open("../fixtures/codeMapBoard.tsx", { width: 500, height: 800, platform: "macos" });
  await app.press("id:fixture-wide");
  await app.press("id:code-map-toggle-direction");
  await app.press("id:code-map-fit-width");
  const viewport = app.layout("id:code-map-viewport")!;
  const content = app.layout("id:code-map-content")!;
  const zoom = fitMapZoom(content.width, viewport.width);
  expect(zoom).toBeLessThan(0.3);
  expect(content.width * zoom).toBeLessThanOrEqual(viewport.width - 24);
  expect(app.texts("id:code-map-zoom-reset")).toEqual([Math.round(zoom * 100) + "%"]);
  await app.press("id:code-map-node-layer-0");
  expect(app.texts("id:fixture-selection")).toEqual(["layer-0"]);
  await app.press("id:code-map-node-layer-7");
  expect(app.texts("id:fixture-selection")).toEqual(["layer-7"]);
  await app.press("id:code-map-drill-layer-7");
  expect(app.texts("id:fixture-drilled")).toEqual(["src/layer-7"]);
  await app.press("id:code-map-zoom-out");
  expect(app.texts("id:code-map-zoom-reset")).toEqual([Math.round(zoom * 100) + "%"]);
  await app.press("id:code-map-zoom-in");
  expect(app.texts("id:code-map-zoom-reset")).toEqual([Math.round(zoom * 1.25 * 100) + "%"]);
  await app.press("id:code-map-zoom-reset");
  expect(app.texts("id:code-map-zoom-reset")).toEqual(["100%"]);
});
