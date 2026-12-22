import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

const PROJECT = {
  id: "proj-git",
  name: "Forge",
  root: "/tmp/forge-project",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

const STATUS = {
  branch: "main",
  upstream: "origin/main",
  ahead: 1,
  behind: 2,
  truncated: false,
  files: [
    {
      path: "src/a.ts",
      oldPath: null,
      index: "M",
      worktree: "",
      status: "M",
      staged: true,
      unstaged: false,
      untracked: false,
    },
    {
      path: "src/b.ts",
      oldPath: null,
      index: "?",
      worktree: "?",
      status: "??",
      staged: false,
      unstaged: true,
      untracked: true,
    },
  ],
};

const DIFF = [
  "diff --git a/src/a.ts b/src/a.ts",
  "index 111..222 100644",
  "--- a/src/a.ts",
  "+++ b/src/a.ts",
  "@@ -1 +1 @@",
  "-old line",
  "+new line",
].join("\n");

async function openGit() {
  const mock = createForgeMock({
    bootstrap: { projects: [PROJECT], settings: { projectId: "proj-git" } },
    routes: {
      "/git/status": STATUS,
      "/git/diff": (body: any) => ({
        path: body ? body.path : "",
        staged: DIFF,
        unstaged: "",
        untracked: false,
        truncated: false,
      }),
      "/git/stage": { ok: true },
      "/git/commit": { ok: true, output: "abc1234 feat: update\nsecond line" },
    },
  });
  const app = await openForge(mock);
  await waitText(app, "今天想让 Forge 做什么？");
  await app.press("id:nav-git");
  await waitText(app, "main");
  return { mock, app };
}

describe("Git page", () => {
  test("shows branch, sync counts and changed files", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/a.ts");
    await waitText(app, "src/b.ts");
    expect(app.texts()).toContain("main");
    expect(textIncludes(app, "main → origin/main · 1 已暂存 / 2 变更")).toBe(true);
    expect(app.texts()).toContain("↑1");
    expect(app.texts()).toContain("↓2");
    expect(app.texts()).toContain("跟踪 origin/main");
    expect(mock.last("/git/status")!.body.workspace).toBe("/tmp/forge-project");
    expect(app.shows("id:git-stage-src/b.ts")).toBe(true);
    expect(app.shows("id:git-unstage-src/a.ts")).toBe(true);
    expect(app.shows("id:git-unstage-src/b.ts")).toBe(false);
  });

  test("selecting a file loads and renders its diff", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/a.ts");
    await app.press("id:git-file-src/a.ts");
    await waitText(app, "+new line");
    expect(mock.last("/git/diff")!.body).toEqual({ workspace: "/tmp/forge-project", path: "src/a.ts" });
    expect(app.texts()).toContain("-old line");
    expect(app.texts()).toContain("已暂存");
  });

  test("stages and unstages files through the backend", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/b.ts");
    await app.press("id:git-stage-src/b.ts");
    await app.waitUntil(() => mock.count("/git/stage") >= 1);
    expect(mock.last("/git/stage")!.body).toEqual({
      workspace: "/tmp/forge-project",
      path: "src/b.ts",
      stage: true,
    });
    await app.press("id:git-unstage-src/a.ts");
    await app.waitUntil(() => mock.count("/git/stage") >= 2);
    expect(mock.last("/git/stage")!.body).toEqual({
      workspace: "/tmp/forge-project",
      path: "src/a.ts",
      stage: false,
    });
  });

  test("commits only when a message is entered and reports the first output line", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/a.ts");
    expect(app.enabled("id:git-commit")).toBe(false);
    await app.type("id:git-commit-message", "feat: update");
    await app.waitUntil(() => app.value("id:git-commit-message") === "feat: update");
    expect(app.enabled("id:git-commit")).toBe(true);
    await app.press("id:git-commit");
    await app.waitUntil(() => mock.count("/git/commit") >= 1);
    expect(mock.last("/git/commit")!.body).toEqual({
      workspace: "/tmp/forge-project",
      message: "feat: update",
    });
    await waitText(app, "已提交：abc1234 feat: update");
    await app.waitUntil(() => app.value("id:git-commit-message") === "");
  });
});
