import { describe, expect, test } from "nsh/test";
import { setLocale } from "../../src/i18n";
import { zh } from "../../src/i18n/locales/zh";
import { en } from "../../src/i18n/locales/en";
import { SETTINGS_SECTIONS } from "../../src/lib/settings";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";

async function delay(app: { waitUntil: (cond: () => boolean, opts?: { timeout?: number }) => Promise<void> }, ms: number): Promise<void> {
  const until = Date.now() + ms;
  await app.waitUntil(() => Date.now() >= until, { timeout: ms + 2000 });
}

function enForZh(zhText: string): string {
  const key = Object.keys(zh).find((k) => (zh as Record<string, string>)[k] === zhText);
  return key ? (en as Record<string, string>)[key] : zhText;
}

const keySet = new Set<string>(Object.keys(zh));

function englishIssues(app: { texts(): string[] }): string[] {
  const issues: string[] = [];
  for (const raw of app.texts()) {
    const text = raw.trim();
    if (!text) continue;
    if (/[\u4e00-\u9fff]/.test(text) && text !== "简体中文") issues.push(`CJK:${text.slice(0, 70)}`);
    if (keySet.has(text) || text.split(" · ").some((part) => keySet.has(part.trim()))) {
      issues.push(`KEY:${text.slice(0, 60)}`);
    }
  }
  return issues;
}

function assertCleanEnglish(app: { texts(): string[] }, label: string): void {
  expect(label && englishIssues(app).join(" || ")).toBe(label && "");
}

describe("Interface language switching and English coverage", () => {
  test("switching language in General settings persists, updates shell, and switches back", async () => {
    setLocale("zh");
    try {
      const mock = createForgeMock();
      const app = await openForge(mock, { platform: "macos" });
      await waitText(app, "今天想让 Forge 做什么？");

      await app.press("id:settings-open");
      await app.waitFor("id:settings-language-en");
      await app.press("id:settings-language-en");
      await app.waitUntil(() => mock.calls.some((c) =>
        c.route === "/settings" && c.body !== null && typeof c.body === "object" && "language" in c.body && c.body.language === "en",
      ));
      await app.waitUntil(() => textIncludes(app, "New Task"));

      await app.press("id:settings-close");
      await waitText(app, enForZh("今天想让 Forge 做什么？"));

      await app.press("id:settings-open");
      await app.waitFor("id:settings-language-zh");
      await app.press("id:settings-language-zh");
      await app.waitUntil(() => textIncludes(app, "新任务"));
      await app.press("id:settings-close");
      await waitText(app, "今天想让 Forge 做什么？");
    } finally {
      setLocale("zh");
    }
  });

  test("persisted English locale renders main pages and settings tabs without Chinese or leaked keys", async () => {
    setLocale("zh");
    try {
      const mock = createForgeMock({
        bootstrap: {
          projects: [{ id: "proj-1", name: "demo", root: "/tmp/forge-project", updatedAt: 1 }],
          missions: [],
          runs: [],
          settings: { projectId: "proj-1", language: "en" },
        },
      });
      const app = await openForge(mock, { platform: "macos" });
      await waitText(app, enForZh("今天想让 Forge 做什么？"));

      const report: Record<string, string[]> = {};
      report["chat"] = englishIssues(app);
      await app.press("id:execution-team");
      await app.waitFor("id:mission-pipeline-cycle");
      report["execution-team"] = englishIssues(app);
      expect(app.shows("id:nav-verify")).toBe(false);
      for (const id of ["git", "graph", "chat", "team"]) {
        await app.press("id:nav-" + id);
        await delay(app, 350);
        report["nav-" + id] = englishIssues(app);
      }

      await app.press("id:settings-open");
      await app.waitFor("id:settings-close");
      for (const section of SETTINGS_SECTIONS) {
        await app.press("id:settings-tab-" + section.id);
        await delay(app, 350);
        report["settings-" + section.id] = englishIssues(app);
      }
      const nonEmpty: Record<string, string[]> = {};
      for (const [k, v] of Object.entries(report)) if (v.length) nonEmpty[k] = v;
      expect(Object.keys(nonEmpty).length ? JSON.stringify(nonEmpty) : "").toBe("");
    } finally {
      setLocale("zh");
    }
  });
});
