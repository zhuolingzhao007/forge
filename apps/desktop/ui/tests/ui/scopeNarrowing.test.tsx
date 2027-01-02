import type { UiSettings } from "../../src/types";
import { describe, expect, test } from "nsh/test";
import {
  DEFAULT_UI_SETTINGS,
  EMPTY_CATALOG,
  createForgeMock,
  openForge,
  waitText,
} from "../support/forgeMock";

const PROJECT = { id: "proj-1", name: "demo", root: "/tmp/demo-project", updatedAt: 1 };

function settingsWithScope(scope: "minimal" | "team" | "full", overrides: Partial<UiSettings> = {}): UiSettings {
  return { ...DEFAULT_UI_SETTINGS, scope, projectId: PROJECT.id, ...overrides };
}

describe("Scope narrowing", () => {
  test("SC-01 minimal scope exposes only chat, basic settings, auto/single and sends non-team runs", async () => {
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: settingsWithScope("minimal") },
      routes: {
        "/run": { runId: "run-minimal", threadId: "thread-minimal", sessionId: "session-minimal" },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");

    expect(app.shows("id:nav-chat")).toBe(true);
    expect(app.shows("id:nav-team")).toBe(false);
    expect(app.shows("id:nav-git")).toBe(false);
    expect(app.shows("id:nav-graph")).toBe(false);

    await app.press("id:settings-open");
    await app.waitFor("id:settings-close");
    for (const tab of ["general", "models", "permissions", "context", "data"]) {
      expect(app.shows("id:settings-tab-" + tab)).toBe(true);
    }
    for (const tab of ["team", "mcp", "skills", "memory", "evolution", "lab", "fabric", "cost"]) {
      expect(app.shows("id:settings-tab-" + tab)).toBe(false);
    }
    await app.press("id:settings-close");
    await app.waitUntil(() => !app.shows("id:settings-close"));

    expect(app.shows("id:execution-auto")).toBe(true);
    expect(app.shows("id:execution-single")).toBe(true);
    expect(app.shows("id:execution-team")).toBe(false);
    expect(app.shows("id:mission-pipeline-cycle")).toBe(false);

    await app.type("id:composer-input", "解释项目结构");
    await app.press("id:send-button");
    await app.waitUntil(() => mock.count("/run") >= 1);
    const body = mock.last("/run")!.body;
    expect(body.executionMode).not.toBe("team");
    expect(body.pipeline == null).toBe(true);
  });

  test("SC-02 switching scope to team reveals team navigation, settings and execution mode", async () => {
    let current = settingsWithScope("minimal");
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
    await app.waitFor("id:settings-tab-general");
    await app.press("id:scope-team");
    await app.waitUntil(() => mock.last("/settings")?.body.scope === "team");
    expect(mock.last("/settings")!.body).toEqual({ scope: "team" });
    await app.waitFor("id:settings-tab-team");
    for (const tab of ["team", "mcp", "skills", "memory"]) {
      expect(app.shows("id:settings-tab-" + tab)).toBe(true);
    }
    for (const tab of ["evolution", "lab", "fabric", "cost"]) {
      expect(app.shows("id:settings-tab-" + tab)).toBe(false);
    }
    await app.press("id:settings-close");
    await app.waitUntil(() => !app.shows("id:settings-close"));

    expect(app.shows("id:nav-chat")).toBe(true);
    expect(app.shows("id:nav-team")).toBe(true);
    expect(app.shows("id:nav-git")).toBe(true);
    expect(app.shows("id:nav-graph")).toBe(true);
    expect(app.shows("id:execution-team")).toBe(true);
  });

  test("SC-03 switching scope to full reveals advanced settings and all navigation", async () => {
    let current = settingsWithScope("team");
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
    await app.waitFor("id:settings-tab-general");
    await app.press("id:scope-full");
    await app.waitUntil(() => mock.last("/settings")?.body.scope === "full");
    expect(mock.last("/settings")!.body).toEqual({ scope: "full" });
    await app.waitFor("id:settings-tab-evolution");
    for (const tab of ["evolution", "lab", "fabric", "cost"]) {
      expect(app.shows("id:settings-tab-" + tab)).toBe(true);
    }
    await app.press("id:settings-close");
    await app.waitUntil(() => !app.shows("id:settings-close"));

    expect(app.shows("id:nav-chat")).toBe(true);
    expect(app.shows("id:nav-team")).toBe(true);
    expect(app.shows("id:nav-git")).toBe(true);
    expect(app.shows("id:nav-graph")).toBe(true);
  });

  test("SC-04 switching from team to minimal falls back to chat and auto execution mode", async () => {
    let current = settingsWithScope("team");
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], settings: current },
      routes: {
        "/settings": (body) => {
          current = { ...current, ...body };
          return { ...EMPTY_CATALOG, settings: current };
        },
        "/teams/list": { teams: [] },
        "/run": { runId: "run-fallback", threadId: "thread-fallback", sessionId: "session-fallback" },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");

    await app.press("id:execution-team");
    await app.waitFor("id:mission-pipeline-cycle");
    await app.press("id:nav-team");
    await app.waitFor("id:team-org-page");

    await app.press("id:settings-open");
    await app.waitFor("id:settings-tab-general");
    await app.press("id:scope-minimal");
    await app.waitUntil(() => mock.last("/settings")?.body.scope === "minimal");
    expect(mock.last("/settings")!.body).toEqual({ scope: "minimal" });
    await app.press("id:settings-close");
    await app.waitUntil(() => !app.shows("id:settings-close"));

    expect(app.shows("id:nav-team")).toBe(false);
    expect(app.shows("id:nav-git")).toBe(false);
    expect(app.shows("id:nav-graph")).toBe(false);
    expect(app.shows("id:nav-chat")).toBe(true);
    expect(app.shows("id:team-org-page")).toBe(false);
    expect(app.shows("id:composer-input")).toBe(true);
    expect(app.shows("id:execution-team")).toBe(false);
    expect(app.shows("id:execution-auto")).toBe(true);
    expect(app.shows("id:mission-pipeline-cycle")).toBe(false);

    await app.type("id:composer-input", "切换后继续对话");
    await app.press("id:send-button");
    await app.waitUntil(() => mock.count("/run") >= 1);
    const body = mock.last("/run")!.body;
    expect(body.executionMode).toBe("auto");
    expect(body.pipeline == null).toBe(true);
  });
});
