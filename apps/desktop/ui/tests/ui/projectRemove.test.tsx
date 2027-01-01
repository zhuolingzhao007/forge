import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

const P1 = { id: "proj-rm-1", name: "alpha", root: "/tmp/alpha", createdAt: 1, updatedAt: 20 };
const P2 = { id: "proj-rm-2", name: "beta", root: "/tmp/beta", createdAt: 1, updatedAt: 10 };

function setupMock(options: { failRemove?: boolean } = {}) {
  const projects = [{ ...P1 }, { ...P2 }];
  const runs = [
    { id: "run-p2", threadId: "thread-p2", projectId: P2.id, project: P2.name, request: "beta task", status: "completed", strategy: "focused", createdAt: 1, updatedAt: 2 },
  ];
  const mock = createForgeMock({
    bootstrap: { projects, runs, settings: { projectId: P1.id } },
    routes: {
      "/project/remove": (body: { projectId: string; mode: "archive" | "delete" }) => {
        if (options.failRemove) throw new Error("项目仍有未结束的任务，请先结束任务");
        if (body.mode === "delete") {
          const idx = projects.findIndex((p) => p.id === body.projectId);
          if (idx >= 0) projects.splice(idx, 1);
          for (let i = runs.length - 1; i >= 0; i--) {
            if (runs[i].projectId === body.projectId) runs.splice(i, 1);
          }
          return { ok: true, mode: body.mode, removedRuns: 1 };
        }
        // Archive hides from the project's list on the server side too (simulate by removing from active list while keeping history).
        const idx = projects.findIndex((p) => p.id === body.projectId);
        if (idx >= 0) projects.splice(idx, 1);
        return { ok: true, mode: body.mode, removedRuns: 0 };
      },
    },
  });
  return { mock, projects, runs };
}

describe("project directory removal", () => {
  test("PR-1 removes a non-current project from the switcher in archive mode without touching current chat", async () => {
    const { mock } = setupMock();
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.waitFor("id:composer-project-trigger", { timeout: 2000 });

    await app.press("id:composer-project-trigger");
    await app.waitFor("id:project-remove-" + P2.id, { timeout: 1500 });
    await app.press("id:project-remove-" + P2.id);

    // Dialog opens over closed popover with archive as default and disk-safety notice visible.
    await app.waitFor("id:project-remove-confirm", { timeout: 2000 });
    await waitText(app, "仅从列表移除（推荐）");
    await waitText(app, "两种操作都不会删除磁盘上的项目文件夹或代码文件。");

    await app.press("id:project-remove-confirm");
    await app.waitUntil(() => mock.count("/project/remove") === 1 && !app.shows("id:project-remove-confirm"), { timeout: 3000 });
    expect(mock.last("/project/remove")?.body).toEqual({ projectId: P2.id, mode: "archive" });

    // Reopening switcher shows P1 and not P2.
    await app.press("id:composer-project-trigger");
    await app.waitFor("id:project-select-" + P1.id, { timeout: 1500 });
    expect(app.shows("id:project-select-" + P2.id)).toBe(false);
  });

  test("PR-2 deleting the current project from the home card in delete mode clears selection and removes its runs", async () => {
    const { mock } = setupMock();
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.waitFor("id:project-remove-entry", { timeout: 2000 });

    // Open dialog then cancel first: cancel must send zero requests.
    await app.press("id:project-remove-entry");
    await app.waitFor("id:project-remove-cancel", { timeout: 1500 });
    await app.press("id:project-remove-cancel");
    await app.waitUntil(() => !app.shows("id:project-remove-cancel"), { timeout: 1500 });
    expect(mock.count("/project/remove")).toBe(0);

    // Reopen and choose hard delete of the currently selected project P1.
    await app.press("id:project-remove-entry");
    await app.waitFor("id:project-remove-mode-delete", { timeout: 1500 });
    await app.press("id:project-remove-mode-delete");
    await waitText(app, "永久删除记录");
    await app.press("id:project-remove-confirm");

    await app.waitUntil(() => mock.count("/project/remove") === 1 && !app.shows("id:project-remove-confirm"), { timeout: 3000 });
    expect(mock.last("/project/remove")?.body.mode).toBe("delete");
    expect(mock.last("/project/remove")?.body.projectId).toBe(P1.id);
    expect(app.shows("id:project-remove-entry")).toBe(false);

    await app.press("id:composer-project-trigger");
    await app.waitFor("id:project-select-" + P2.id, { timeout: 1500 });
    expect(app.shows("id:project-select-" + P1.id)).toBe(false);
  });

  test("PR-3 server rejection keeps dialog open with inline error and allows cancel", async () => {
    const { mock } = setupMock({ failRemove: true });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.waitFor("id:composer-project-trigger", { timeout: 2000 });

    await app.press("id:composer-project-trigger");
    await app.waitFor("id:project-remove-" + P2.id, { timeout: 1500 });
    await app.press("id:project-remove-" + P2.id);
    await app.waitFor("id:project-remove-confirm", { timeout: 1500 });
    await app.press("id:project-remove-confirm");

    await app.waitUntil(() => textIncludes(app, "项目仍有未结束的任务，请先结束任务"), { timeout: 2000 });
    expect(app.shows("id:project-remove-confirm")).toBe(true);
    expect(mock.count("/project/remove")).toBe(1);

    await app.press("id:project-remove-cancel");
    await app.waitUntil(() => !app.shows("id:project-remove-cancel"), { timeout: 1500 });
  });
});
