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

const BRANCHES = {
  current: "main",
  branches: [
    {
      name: "main",
      upstream: "origin/main",
      shortSha: "abc1234",
      subject: "initial commit",
      time: 1_700_000_000,
      isCurrent: true,
    },
    {
      name: "feat/x",
      upstream: "",
      shortSha: "def5678",
      subject: "feature work",
      time: 1_700_000_500,
      isCurrent: false,
    },
  ],
};

const LOG = {
  commits: [
    {
      sha: "abc1234def5678",
      shortSha: "abc1234",
      author: "UI Test",
      time: 1_700_000_500,
      subject: "second commit",
      refs: "HEAD -> main",
    },
    {
      sha: "0001111aaa2222",
      shortSha: "0001111",
      author: "UI Test",
      time: 1_700_000_000,
      subject: "initial commit",
      refs: "",
    },
  ],
};

const SHOW = {
  sha: "abc1234def5678",
  shortSha: "abc1234",
  author: "UI Test",
  email: "ui-test@example.com",
  time: 1_700_000_500,
  subject: "second commit",
  body: "details in body",
  files: [{ path: "src/a.ts", additions: 1, deletions: 1 }],
  diff: DIFF,
  truncated: false,
};

async function openGit() {
  const mock = createForgeMock({
    bootstrap: { projects: [PROJECT], settings: { projectId: "proj-git" } },
    routes: {
      "/git/status": STATUS,
      "/git/diff": (body) => ({
        path: body ? body.path : "",
        staged: DIFF,
        unstaged: "",
        untracked: false,
        truncated: false,
      }),
      "/git/stage": (body) => ({ ok: true, stage: body.stage, count: "paths" in body ? body.paths.length : 1 }),
      "/git/commit": { ok: true, output: "abc1234 feat: update\nsecond line" },
      "/git/branches": BRANCHES,
      "/git/branch/create": (body) => ({ ok: true, branch: body.name }),
      "/git/branch/switch": (body) => ({ ok: true, branch: body.name }),
      "/git/log": LOG,
      "/git/show": SHOW,
      "/git/discard": (body) => ({ ok: true, path: body.path, untracked: true }),
      "/git/sync": (body) => ({ ok: true, op: body.op, output: "Already up to date." }),
      "/git/ai/commit-message": { message: "feat: add git panel" },
      "/git/ai/review": {
        summary: "整体改动合理，但有一处边界问题。",
        issues: [
          { severity: "high", path: "src/a.ts", line: 12, title: "空指针风险", detail: "未判空" },
        ],
        truncated: false,
      },
      "/git/ai/explain": (body) => ({
        explanation: "sha" in body ? "提交解释内容" : "文件解释内容",
        truncated: false,
      }),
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
    expect(mock.count("/git/status")).toBe(1);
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
    await app.type("id:git-commit-message", "保留提交草稿");
    await app.press("id:git-file-src/b.ts");
    await app.waitUntil(() => mock.last("/git/diff")?.body.path === "src/b.ts");
    expect(app.value("id:git-commit-message")).toBe("保留提交草稿");
    expect(app.shows("id:git-detail-motion")).toBe(true);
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

  test("lists branches, creates a branch and switches to the selected one", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/a.ts");
    await app.press("id:git-tab-branches");
    await waitText(app, "feat/x");
    expect(app.shows("id:git-branch-main")).toBe(true);
    expect(app.texts()).toContain("当前");

    await app.press("id:git-branch-feat/x");
    await app.waitUntil(() => app.enabled("id:git-branch-switch"));
    await app.press("id:git-branch-switch");
    await app.waitUntil(() => mock.count("/git/branch/switch") >= 1);
    expect(mock.last("/git/branch/switch")!.body).toEqual({
      workspace: "/tmp/forge-project",
      name: "feat/x",
    });
    await waitText(app, "已切换到分支 feat/x");

    await app.type("id:git-branch-input", "feat/new");
    await app.waitUntil(() => app.value("id:git-branch-input") === "feat/new");
    await app.press("id:git-branch-create");
    await app.waitUntil(() => mock.count("/git/branch/create") >= 1);
    expect(mock.last("/git/branch/create")!.body).toEqual({
      workspace: "/tmp/forge-project",
      name: "feat/new",
    });
  });

  test("shows commit history and opens commit detail", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/a.ts");
    await app.press("id:git-tab-history");
    await waitText(app, "second commit");
    expect(app.shows("id:git-commit-item-abc1234")).toBe(true);
    await app.press("id:git-commit-item-abc1234");
    await app.waitUntil(() => mock.count("/git/show") >= 1);
    expect(mock.last("/git/show")!.body).toEqual({
      workspace: "/tmp/forge-project",
      sha: "abc1234def5678",
    });
    await waitText(app, "details in body");
    await waitText(app, "变更文件 (1)");
    expect(app.texts()).toContain("+1");
    expect(app.texts()).toContain("-1");
  });

  test("stages all and unstages all changed files in one call", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/a.ts");
    await app.press("id:git-stage-all");
    await app.waitUntil(() => mock.count("/git/stage") >= 1);
    expect(mock.last("/git/stage")!.body).toEqual({
      workspace: "/tmp/forge-project",
      paths: ["src/b.ts"],
      stage: true,
    });
    await app.press("id:git-unstage-all");
    await app.waitUntil(() => mock.count("/git/stage") >= 2);
    expect(mock.last("/git/stage")!.body).toEqual({
      workspace: "/tmp/forge-project",
      paths: ["src/a.ts"],
      stage: false,
    });
  });

  test("asks for confirmation before discarding a file change", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/b.ts");
    await app.press("id:git-file-src/b.ts");
    await app.waitUntil(() => app.shows("id:git-discard-btn"));
    await app.press("id:git-discard-btn");
    await waitText(app, "确定删除这个未跟踪文件？文件会从磁盘移除。");
    await app.press("id:git-discard-cancel");
    await app.waitUntil(() => !app.shows("id:git-discard-confirm"));
    expect(mock.count("/git/discard")).toBe(0);

    await app.press("id:git-discard-btn");
    await app.waitUntil(() => app.shows("id:git-discard-confirm"));
    await app.press("id:git-discard-confirm");
    await app.waitUntil(() => mock.count("/git/discard") >= 1);
    expect(mock.last("/git/discard")!.body).toEqual({
      workspace: "/tmp/forge-project",
      path: "src/b.ts",
    });
    await waitText(app, "已删除未跟踪文件 src/b.ts");
  });

  test("syncs with the remote through pull and push buttons", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/a.ts");
    await app.press("id:git-sync-pull");
    await app.waitUntil(() => mock.count("/git/sync") >= 1);
    expect(mock.last("/git/sync")!.body).toEqual({
      workspace: "/tmp/forge-project",
      op: "pull",
    });
    await waitText(app, "拉取完成：Already up to date.");
    await app.press("id:git-sync-push");
    await app.waitUntil(() => mock.count("/git/sync") >= 2);
    expect(mock.last("/git/sync")!.body).toEqual({
      workspace: "/tmp/forge-project",
      op: "push",
    });
  });

  test("fills the commit composer with an AI-generated message", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/a.ts");
    await app.waitUntil(() => app.enabled("id:git-ai-message"));
    await app.press("id:git-ai-message");
    await app.waitUntil(() => mock.count("/git/ai/commit-message") >= 1);
    expect(mock.last("/git/ai/commit-message")!.body).toEqual({
      workspace: "/tmp/forge-project",
    });
    await app.waitUntil(() => app.value("id:git-commit-message") === "feat: add git panel");
    await waitText(app, "已生成提交信息");
    expect(app.enabled("id:git-commit")).toBe(true);
  });

  test("runs AI review and renders structured findings inline", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/a.ts");
    await app.press("id:git-ai-review");
    await app.waitUntil(() => mock.count("/git/ai/review") >= 1);
    expect(mock.last("/git/ai/review")!.body).toEqual({
      workspace: "/tmp/forge-project",
      scope: "all",
    });
    await waitText(app, "整体改动合理，但有一处边界问题。");
    expect(app.shows("id:git-ai-review-result")).toBe(true);
    await waitText(app, "空指针风险");
    await waitText(app, "src/a.ts:12");
    await waitText(app, "未判空");

    await app.press("id:git-ai-review-scope-staged");
    await app.waitUntil(() => !app.shows("id:git-ai-review-result"));
    await app.press("id:git-ai-review");
    await app.waitUntil(() => mock.count("/git/ai/review") >= 2);
    expect(mock.last("/git/ai/review")!.body).toEqual({
      workspace: "/tmp/forge-project",
      scope: "staged",
    });
    await app.press("id:git-ai-review-close");
    await app.waitUntil(() => !app.shows("id:git-ai-review-result"));
  });

  test("explains a selected file diff and a commit diff with AI", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/a.ts");
    await app.press("id:git-file-src/a.ts");
    await app.waitUntil(() => app.enabled("id:git-ai-explain"));
    await app.press("id:git-ai-explain");
    await app.waitUntil(() => mock.count("/git/ai/explain") >= 1);
    expect(mock.last("/git/ai/explain")!.body).toEqual({
      workspace: "/tmp/forge-project",
      path: "src/a.ts",
    });
    await waitText(app, "文件解释内容");
    expect(app.shows("id:git-ai-explain-result")).toBe(true);
    await app.press("id:git-ai-explain-close");
    await app.waitUntil(() => !app.shows("id:git-ai-explain-result"));

    await app.press("id:git-tab-history");
    await waitText(app, "second commit");
    await app.press("id:git-commit-item-abc1234");
    await app.waitUntil(() => app.shows("id:git-ai-explain-commit"));
    await app.press("id:git-ai-explain-commit");
    await app.waitUntil(() => mock.count("/git/ai/explain") >= 2);
    expect(mock.last("/git/ai/explain")!.body).toEqual({
      workspace: "/tmp/forge-project",
      sha: "abc1234def5678",
    });
    await waitText(app, "提交解释内容");
    expect(app.shows("id:git-ai-explain-commit-result")).toBe(true);
  });

  test("shows an error notice when an AI git request fails", async () => {
    const { mock, app } = await openGit();
    await waitText(app, "src/a.ts");
    mock.set("/git/ai/review", () => Promise.reject(new Error("model unavailable")));
    await app.press("id:git-ai-review");
    await waitText(app, "AI 审查失败: Error: model unavailable");
    expect(app.shows("id:git-ai-review-result")).toBe(false);
  });
});
