import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

describe("animated controls", () => {
  for (const reducedMotion of [false, true]) {
    test(`keeps popup selection, dismissal and input usable with reduced motion ${reducedMotion}`, async () => {
      const app = await openForge(createForgeMock(), { reducedMotion });
      await waitText(app, "今天想让 Forge 做什么？");

      await app.press("id:composer-more-options");
      await app.waitFor("id:thinking-option-high", { timeout: 1500 });
      await app.press("id:thinking-option-high");
      await app.waitUntil(() => !app.shows("id:thinking-option-high"), { timeout: 1500 });
      expect(app.texts("id:composer-more-options").join(" ")).toContain("高");

      await app.press("id:composer-more-options");
      await app.waitFor("id:thinking-option-medium", { timeout: 1500 });
      await app.keyboard.press("escape");
      await app.waitUntil(() => !app.shows("id:thinking-option-medium"), { timeout: 1500 });
      await app.type("id:composer-input", "继续输入");
      expect(app.value("id:composer-input")).toBe("继续输入");
    });
  }

  test("copies the full answer while its confirmation glyph changes", async () => {
    const row = {
      id: "copy-run", threadId: "copy-thread", projectId: "copy-project",
      project: "Forge", request: "复制回答", status: "completed", strategy: "focused",
      createdAt: 1_700_000_000_000, updatedAt: 1_700_000_002_500,
    };
    const answer = "完整回答和代码都应原样保留。";
    const mock = createForgeMock({
      bootstrap: {
        projects: [{ id: "copy-project", name: "Forge", root: "/tmp/forge-copy-test", updatedAt: 1 }],
        runs: [row], settings: { projectId: "copy-project" },
      },
      routes: {
        "/events": () => ({
          run: { ...row, transcriptError: null, model: "magpie / flash" },
          events: [], report: null, toolCalls: [], files: [], verification: [],
          plan: null, attachments: [], transcript: answer, segments: [],
          threadId: "copy-thread", usage: null, contextUsage: null,
          model: "magpie / flash", skills: [],
        }),
      },
    });
    const app = await openForge(mock);
    await app.waitFor("id:task-open-copy-thread", { timeout: 1500 });
    await app.press("id:task-open-copy-thread");
    await waitText(app, answer);
    expect(app.viewStyle("id:user-message-run-copy-run")!.effectiveOpacity).toBe(1);
    await app.press("id:copy-assistant-run-copy-run");
    await waitText(app, "已复制");
    expect(app.clipboard()).toBe(answer);
    expect(textIncludes(app, answer)).toBe(true);
  });
});
