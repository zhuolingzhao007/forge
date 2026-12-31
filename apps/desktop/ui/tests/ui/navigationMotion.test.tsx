import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, waitText } from "../support/forgeMock";

const PROJECT = { id: "motion-project", name: "Motion", root: "/tmp/motion-project" };

describe("Navigation content motion", () => {
  for (const reducedMotion of [false, true]) {
    test(`keeps tree filtering usable through folder motion and refresh with reducedMotion=${reducedMotion}`, async () => {
      const mock = createForgeMock({
        bootstrap: { projects: [PROJECT], settings: { projectId: PROJECT.id } },
        routes: { "/project/tree": { files: ["README.md", "src/app.ts", "src/lib.rs"], truncated: false } },
      });
      const app = await openForge(mock, { reducedMotion });
      await app.press("id:toggle-inspector");
      await app.waitFor("id:right-panel-task");
      await waitText(app, "README.md");
      await app.press("label:文件夹 src");
      await app.waitUntil(() => !app.shows("id:tree-icon-src/app.ts"));
      await app.press("label:文件夹 src");
      await app.waitFor("id:tree-icon-src/app.ts");
      await app.type("id:project-tree-filter", "app.ts");
      const refreshes = mock.count("/project/tree");
      await app.press("id:project-tree-refresh");
      await app.waitUntil(() => mock.count("/project/tree") > refreshes);
      expect(app.value("id:project-tree-filter")).toBe("app.ts");
      expect(app.shows("label:文件 src/app.ts")).toBe(true);
      expect(app.shows("label:文件 src/lib.rs")).toBe(false);
    });
  }

  test("moves settings selection without clearing the navigation query or opening another dialog", async () => {
    const app = await openForge(createForgeMock({ bootstrap: { projects: [PROJECT] } }));
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.type("id:settings-search", "模型");
    await app.press("id:settings-tab-models");
    expect(app.value("id:settings-search")).toBe("模型");
    expect(app.count("id:settings-close")).toBe(1);
    await app.clear("id:settings-search");
    await app.press("id:settings-tab-general");
    expect(app.count("id:settings-close")).toBe(1);
    expect(app.shows("id:settings-save-status")).toBe(true);
  });

  test("reverses onboarding steps without completing or duplicating their content", async () => {
    const mock = createForgeMock({ bootstrap: { settings: { onboardingDone: false } } });
    const app = await openForge(mock);
    await waitText(app, "欢迎使用 Forge");
    await app.press("id:onboarding-next");
    await waitText(app, "连接工作区与运行时");
    await app.press("id:onboarding-prev");
    await waitText(app, "欢迎使用 Forge");
    expect(app.count("id:onboarding-step-content")).toBe(1);
    expect(app.shows("id:onboarding-prev")).toBe(false);
    expect(app.shows("id:onboarding-done")).toBe(false);
    expect(mock.count("/settings")).toBe(0);
  });
});
