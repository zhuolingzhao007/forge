import { describe, expect, test, type App } from "nsh/test";
import { setLocale } from "../../src/i18n";
import { modelValue } from "../../src/lib/models";
import type { AgentInfo, ModelInfo, SkillInfo } from "../../src/types";
import { createForgeMock, openForge } from "../support/forgeMock";
import { expectInputHeight, expectInside, layoutNode, withLayoutDiagnostics } from "../support/layoutAssertions";

const windowSize = { width: 1000, height: 380 };
const models: ModelInfo[] = Array.from({ length: 18 }, (_, index) => ({
  provider: "layout-provider",
  id: "model-" + String(index).padStart(2, "0"),
  name: "Model with a long description that needs truncation inside a narrow selection popover " + index,
}));
const agents: AgentInfo[] = Array.from({ length: 12 }, (_, index) => ({
  id: "layout-agent-" + index,
  alias: "layout-agent-" + index,
  name: "Agent " + index,
  description: "A long description of this agent and its capabilities that must fit inside the available width.",
  instructions: "Review the assigned files.",
  skills: [], tools: [], builtin: false, revision: 1,
}));
const skills: SkillInfo[] = Array.from({ length: 18 }, (_, index) => ({
  id: "layout-skill-" + String(index).padStart(2, "0"),
  version: "1.0.0",
  description: "Skill with a long description to exercise the real settings detail and list layout.",
  content: "# Review\nInspect the changes and summarize the findings.",
  phases: ["planning", "implementation", "verification"],
  requiresTools: [], maxContextTokens: 1200, manual: false, builtin: false, source: "overlay",
}));

function expectPopup(app: App): void {
  const popup = layoutNode(app, "choice-popover");
  expect(popup.frame.x).toBeGreaterThanOrEqual(-1);
  expect(popup.frame.y).toBeGreaterThanOrEqual(-1);
  expect(popup.frame.x + popup.frame.width).toBeLessThanOrEqual(windowSize.width + 1);
  expect(popup.frame.y + popup.frame.height).toBeLessThanOrEqual(windowSize.height + 1);
  expectInside(layoutNode(app, "choice-popover-list"), popup);
  expectInside(layoutNode(app, "choice-popover-footer-note"), popup);
}

describe("Real page layout in short desktop windows", () => {
  for (const language of ["zh", "en"] as const) {
    test(language + " model picker keeps search and footer visible and selects its last row", async () => {
      setLocale(language);
      try {
        const mock = createForgeMock({ bootstrap: { models, settings: { language } } });
        const app = await openForge(mock, { ...windowSize, platform: "macos" });
        await withLayoutDiagnostics(app, language + " model picker", async () => {
          await app.waitFor("id:composer-model-trigger");
          await app.press("id:composer-model-trigger");
          await app.waitFor("id:model-search");
          expectPopup(app);
          expectInputHeight(app, "model-search");
          await app.scroll("id:choice-popover-list", 2200);
          const last = "model-option-" + modelValue(models[models.length - 1]!);
          expectInside(layoutNode(app, last), layoutNode(app, "choice-popover-list"));
          await app.press("id:" + last);
          await app.waitUntil(() => !app.shows("id:model-search"));
          await app.press("id:composer-model-trigger");
          await app.waitFor("id:model-search");
          await app.scroll("id:choice-popover-list", 2200);
          expect(app.accessibility("id:" + last)?.selected).toBe(true);
        });
      } finally { setLocale("zh"); }
    });

    test(language + " agent picker scrolls long descriptions and selects the last agent", async () => {
      setLocale(language);
      try {
        const mock = createForgeMock({
          bootstrap: { settings: { language, showShortcutHints: true } },
          routes: { "/agents": { agents } },
        });
        const app = await openForge(mock, { ...windowSize, platform: "macos" });
        await withLayoutDiagnostics(app, language + " agent picker", async () => {
          await app.waitFor("id:composer-more-options");
          await app.press("id:composer-more-options");
          await app.waitFor("id:agent-option-layout-agent-0");
          expectPopup(app);
          await app.scroll("id:choice-popover-list", 2200);
          expectInside(layoutNode(app, "agent-option-layout-agent-11"), layoutNode(app, "choice-popover-list"));
          await app.press("id:agent-option-layout-agent-11");
          await app.waitUntil(() => !app.shows("id:agent-option-layout-agent-11"));
          await app.press("id:composer-more-options");
          await app.waitFor("id:agent-option-layout-agent-11");
          await app.scroll("id:choice-popover-list", 2200);
          expect(app.accessibility("id:agent-option-layout-agent-11")?.selected).toBe(true);
        });
      } finally { setLocale("zh"); }
    });

    test(language + " approval picker preserves its footer while reaching the last policy", async () => {
      setLocale(language);
      try {
        const mock = createForgeMock({ bootstrap: { settings: { language } } });
        const app = await openForge(mock, { ...windowSize, platform: "macos" });
        await withLayoutDiagnostics(app, language + " approval picker", async () => {
          await app.waitFor("id:approval-policy");
          await app.press("id:approval-policy");
          await app.waitFor("id:approval-policy-option-allow");
          expectPopup(app);
          const list = layoutNode(app, "choice-popover-list");
          const lastPolicy = layoutNode(app, "approval-policy-option-readonly");
          if (lastPolicy.frame.y + lastPolicy.frame.height > list.frame.y + list.frame.height) {
            await app.scroll("id:choice-popover-list", 500);
          }
          expectInside(layoutNode(app, "approval-policy-option-readonly"), layoutNode(app, "choice-popover-list"));
          await app.press("id:approval-policy-option-readonly");
          await app.waitUntil(() => !app.shows("id:approval-policy-option-readonly"));
          await app.press("id:approval-policy");
          await app.waitFor("id:approval-policy-option-readonly");
          expect(app.accessibility("id:approval-policy-option-readonly")?.selected).toBe(true);
        });
      } finally { setLocale("zh"); }
    });

    test(language + " Skills settings keeps its search usable and opens the final skill", async () => {
      setLocale(language);
      try {
        const mock = createForgeMock({
          bootstrap: { settings: { language } }, routes: { "/skills": { skills } },
        });
        const app = await openForge(mock, { ...windowSize, platform: "macos" });
        await withLayoutDiagnostics(app, language + " Skills settings", async () => {
          await app.waitFor("id:settings-open");
          await app.press("id:settings-open");
          await app.press("id:settings-tab-skills");
          await app.waitFor("id:skill-search");
          const modal = layoutNode(app, "settings-modal");
          expectInside(layoutNode(app, "skill-search"), modal);
          expectInside(layoutNode(app, "skill-results"), modal);
          expectInputHeight(app, "skill-search");
          await app.scroll("id:skill-results", 2200);
          expectInside(layoutNode(app, "skill-select-layout-skill-17"), layoutNode(app, "skill-results"));
          await app.press("id:skill-select-layout-skill-17");
          await app.waitFor("id:skill-detail-layout-skill-17");
          await app.type("id:skill-search", "layout-skill-17");
          await app.waitUntil(() => !app.shows("id:skill-select-layout-skill-00"));
          expect(app.shows("id:skill-select-layout-skill-17")).toBe(true);
        });
      } finally { setLocale("zh"); }
    });
  }
});
