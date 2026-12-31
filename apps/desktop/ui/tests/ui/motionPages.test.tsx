import { describe, expect, open, test } from "nsh/test";
import { createForgeMock, openForge, waitText } from "../support/forgeMock";

describe("Page motion", () => {
  for (const reducedMotion of [false, true]) {
    test("quick navigation releases the previous page and its draft (reduced motion: " + reducedMotion + ")", async () => {
      const app = await open("../fixtures/motionPages.tsx", { width: 960, height: 640, clock: {}, reducedMotion });
      await app.type("id:motion-page-draft", "first page draft");
      await app.clock!.pause();
      await app.press("id:motion-nav-detail");
      expect(app.viewStyle("id:page-outlet-workspace")).toBe(null);
      expect(app.value("id:motion-page-draft")).toBe("");
      await app.press("id:motion-nav-workspace");
      expect(app.viewStyle("id:page-outlet-detail")).toBe(null);
      expect(app.value("id:motion-page-draft")).toBe("");
      await app.type("id:motion-page-draft", "new draft");
      expect(app.value("id:motion-page-draft")).toBe("new draft");
      await app.clock!.runFor(300);
      expect(app.viewStyle("id:page-outlet-workspace")!.effectiveOpacity).toBe(1);
    });
  }

  test("closing and reopening a panel immediately releases stale controls", async () => {
    const project = { id: "motion-project", name: "Motion", root: "/tmp/forge-motion" };
    const app = await openForge(createForgeMock({
      bootstrap: { projects: [project], settings: { projectId: project.id } },
    }), { clock: {} });
    await waitText(app, "今天想让 Forge 做什么？");
    expect(app.shows("id:right-panel-task")).toBe(false);
    await app.press("id:toggle-inspector");
    await app.clock!.runFor(300);
    await app.waitFor("id:right-panel-task");
    const openPageWidth = app.layout("id:page-outlet-chat")!.width;
    await app.clock!.pause();
    await app.press("id:right-panel-close");
    expect(app.count("id:right-panel-task")).toBe(0);
    expect(app.count("id:right-panel-close")).toBe(0);
    expect(app.layout("id:right-panel-slot")?.width ?? 0).toBe(0);
    await app.press("id:toggle-inspector");
    expect(app.count("id:right-panel-task")).toBe(1);
    await app.clock!.runFor(300);
    expect(app.layout("id:right-panel-task")!.width > 0).toBe(true);
    expect(app.layout("id:right-panel-slot")!.width > 0).toBe(true);
    await app.press("id:right-panel-close");
    expect(app.count("id:right-panel-task")).toBe(0);
    await app.clock!.runFor(300);
    expect(app.layout("id:right-panel-slot")?.width ?? 0).toBe(0);
    expect(app.layout("id:page-outlet-chat")!.width > openPageWidth).toBe(true);
    await app.press("id:toggle-inspector");
    await app.clock!.runFor(300);
    await app.setViewport(1040, 800);
    expect(app.shows("id:right-panel-task")).toBe(false);
    expect(app.layout("id:right-panel-slot")?.width ?? 0).toBe(0);
    await app.setViewport(1280, 800);
    expect(app.shows("id:right-panel-task")).toBe(true);
    expect(app.layout("id:right-panel-slot")!.width > 0).toBe(true);
  });
});
