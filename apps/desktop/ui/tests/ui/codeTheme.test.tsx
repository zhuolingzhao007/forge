import type { UiSettings } from "../../src/types";
import { describe, expect, test } from "nsh/test";
import { DEFAULT_UI_SETTINGS, EMPTY_CATALOG, createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

const PROJECT = { id: "proj-1", name: "demo", root: "/tmp/demo-project", updatedAt: 1 };

describe("Code theme settings", () => {
  test("lists presets with live preview, moves the selection and saves codeTheme immediately", async () => {
    let current: UiSettings = { ...DEFAULT_UI_SETTINGS, projectId: "proj-1" };
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: current },
      routes: {
        "/settings": (body) => {
          current = { ...current, ...body };
          return { ...EMPTY_CATALOG, settings: current };
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await waitText(app, "代码主题");
    expect(app.shows("id:settings-code-theme-default")).toBe(true);
    expect(app.shows("id:settings-code-theme-github")).toBe(true);
    expect(app.shows("id:settings-code-theme-dracula")).toBe(true);
    expect(app.shows("id:settings-code-theme-tokyo-night")).toBe(true);
    expect(app.shows("id:settings-code-theme-selected-default")).toBe(true);
    expect(app.shows("id:settings-code-theme-selected-dracula")).toBe(false);
    expect(textIncludes(app, "实时预览")).toBe(true);
    expect(textIncludes(app, "interface Task")).toBe(true);

    await app.press("id:settings-code-theme-dracula");
    await app.waitUntil(() => mock.count("/settings") >= 1);
    const body = mock.last("/settings")!.body;
    expect(body.codeTheme).toBe("dracula");
    expect(body.theme).toBeUndefined();
    await app.waitUntil(() => app.shows("id:settings-code-theme-selected-dracula"));
    expect(app.shows("id:settings-code-theme-selected-default")).toBe(false);
    expect(app.shows("id:settings-close")).toBe(true);

    // Switching back to the built-in default is also persisted and moves the check.
    await app.press("id:settings-code-theme-default");
    await app.waitUntil(() => mock.count("/settings") >= 2);
    expect(mock.last("/settings")!.body.codeTheme).toBe("default");
    await app.waitUntil(() => app.shows("id:settings-code-theme-selected-default"));
    expect(app.shows("id:settings-code-theme-selected-dracula")).toBe(false);
  });

  test("restores a saved code theme from bootstrap settings and marks its card selected", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { ...DEFAULT_UI_SETTINGS, projectId: "proj-1", codeTheme: "monokai" } },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await waitText(app, "代码主题");
    expect(app.shows("id:settings-code-theme-selected-monokai")).toBe(true);
    expect(app.shows("id:settings-code-theme-selected-default")).toBe(false);
  });

  test("rolls the selection back when saving the code theme fails", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: { ...DEFAULT_UI_SETTINGS, projectId: "proj-1" } },
      routes: {
        "/settings": () => {
          throw new Error("disk full");
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await waitText(app, "代码主题");
    await app.press("id:settings-code-theme-github");
    await app.waitUntil(() => app.shows("id:settings-save-error"));
    await app.waitUntil(() => app.shows("id:settings-code-theme-selected-default"));
    expect(app.shows("id:settings-code-theme-selected-github")).toBe(false);
  });
});
