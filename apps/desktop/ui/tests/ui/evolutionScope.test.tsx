import type { RequestBody } from "../../src/api";
import type { EvolutionProposal } from "../../src/types";
import { describe, expect, test } from "nsh/test";
import { createForgeMock, type MockRoutes, openForge, textIncludes, waitText } from "../support/forgeMock";

const P1 = { id: "p1", name: "Alpha", root: "/tmp/alpha" };
const P2 = { id: "p2", name: "Beta", root: "/tmp/beta" };

function proposal(id: string, targetKind: string, change: Record<string, unknown>, title: string) {
  return {
    id,
    target_kind: targetKind,
    target_id: change.skill_id ? String(change.skill_id) : targetKind === "tool" ? "global" : null,
    hypothesis: "项目绑定测试假设",
    proposed_change: { title, ...change },
    risk: "low",
    status: "candidate",
    revision: 1,
    created_at: 1,
    updated_at: 1,
  };
}

const DATASET = [
  proposal("pr-p2", "knowledge", { project_scope_id: "p2", scope_preference: "project", rule: "beta only" }, "Beta 经验"),
  proposal("pr-p1", "knowledge", { project_scope_id: "p1", scope_preference: "project", rule: "alpha only" }, "Alpha 经验"),
  proposal("pr-skill-p1", "skill", { skill_id: "alpha-skill", project_scope_id: "p1", scope_preference: "project", content: "body" }, "Alpha 技能"),
  proposal("pr-tool", "tool", { config: { max_read_chars: 8000 } }, "工具输出上限"),
];

function scopeFilter(items: EvolutionProposal[], body: RequestBody<"/evolution/proposals">) {
  if (body?.view_scope !== "project") return items;
  const pid = body.project_id;
  return items.filter((p) => {
    const spid = p.proposed_change?.project_scope_id;
    if (typeof spid === "string" && spid !== "global") return spid === pid;
    return true; // global / unassigned items stay visible in project view
  });
}

function evolutionRoutes(): MockRoutes {
  return {
    "/evolution/opportunities": { opportunities: [] },
    "/evolution/proposals": (body) => ({ proposals: scopeFilter(DATASET, body) }),
    "/evolution/experiments": { experiments: [] },
    "/evolution/active": { active: [] },
    "/evolution/promotions": { promotions: [] },
    "/evolution/effectiveness": { rows: [] },
    "/evolution/scan": { opportunities: [] },
    "/evolution/promote": (body) => ({
      promotion: { id: "promo", target_kind: "skill", target_id: "alpha-skill", decision: "promoted", created_at: 1 },
      active: {
        target_kind: "skill", target_id: "alpha-skill", active_revision: 1, generation: 1, updated_at: 1,
        scope_kind: body.scope_mode, scope_id: body.scope_mode === "project" ? "p1" : "*",
      },
    }),
    "/evolution/insights/analyze": (body) => ({
      summary: "分析总结",
      findings: [
        {
          area: "workflow",
          priority: "high",
          title: "增量构建",
          evidence: "平均耗时 120s",
          suggestion: "启用增量编译",
          targetKind: "skill",
          scope: "project",
        },
      ],
      analyzed: {
        runs: body?.projectId ? 2 : 5,
        missions: 0,
        observations: 1,
        truncated: false,
        scope: body?.projectId ? "project" : "global",
      },
      generatedAt: 1000,
    }),
    "/evolution/insights/apply": () => ({
      created: [{ index: 0, id: "created-prop-1", targetKind: "skill", title: "增量构建" }],
      skipped: [],
    }),
  };
}

async function openScopeEvolution() {
  const mock = createForgeMock({
    bootstrap: { projects: [P1, P2], settings: { projectId: "p1" } },
    routes: evolutionRoutes(),
  });
  const app = await openForge(mock);
  await waitText(app, "今天想让 Forge 做什么？");
  await app.press("id:settings-open");
  await app.waitFor("id:settings-tab-evolution");
  await app.press("id:settings-tab-evolution");
  await waitText(app, "扫描机会");
  return { mock, app };
}

describe("Evolution Center project binding", () => {
  test("defaults to current project view and switches to all projects on demand", async () => {
    const { mock, app } = await openScopeEvolution();
    await waitText(app, "Alpha 经验");
    expect(textIncludes(app, "Beta 经验")).toBe(false);
    const listCalls = mock.calls.filter((c) => c.route === "/evolution/proposals");
    expect(listCalls.length).toBe(1);
    expect(listCalls[listCalls.length - 1].body.view_scope).toBe("project");
    expect(listCalls[listCalls.length - 1].body.project_id).toBe("p1");

    await app.press("id:evolution-view-scope-all");
    await waitText(app, "Beta 经验");
    const after = mock.calls.filter((c) => c.route === "/evolution/proposals");
    expect(after[after.length - 1].body.view_scope).toBe("all");

    await app.press("id:evolution-view-scope-project");
    await app.waitUntil(() => !textIncludes(app, "Beta 经验"), { timeout: 3000 });
  });

  test("skill proposal offers scope toggle and passes scope_mode on promote; tool stays global", async () => {
    const { mock, app } = await openScopeEvolution();
    await waitText(app, "Alpha 经验");
    expect(app.shows("id:scope-mode-global-pr-tool")).toBe(false);

    await app.press("id:promote-pr-skill-p1");
    await app.waitFor("id:evolution-override-confirm");
    await app.press("id:evolution-override-confirm");
    await app.waitUntil(() => mock.count("/evolution/promote") === 1, { timeout: 3000 });
    const firstPromote = mock.last("/evolution/promote")!;
    expect(firstPromote.body.scope_mode).toBe("project");
    expect(firstPromote.body.project_id).toBe("p1");

    await app.press("id:scope-mode-global-pr-skill-p1");
    await app.press("id:promote-pr-skill-p1");
    await app.waitFor("id:evolution-override-confirm");
    await app.press("id:evolution-override-confirm");
    await app.waitUntil(() => mock.count("/evolution/promote") === 2, { timeout: 3000 });
    expect(mock.last("/evolution/promote")!.body.scope_mode).toBe("global");

    await app.press("id:promote-pr-tool");
    await app.waitFor("id:evolution-override-confirm");
    await app.press("id:evolution-override-confirm");
    await app.waitUntil(() => mock.count("/evolution/promote") === 3, { timeout: 3000 });
    expect(mock.last("/evolution/promote")!.body.scope_mode).toBe("global");
  });

  test("AI analysis respects analysis scope and per-finding scope override on apply", async () => {
    const { mock, app } = await openScopeEvolution();
    await app.press("id:evolution-insights-analyze");
    await waitText(app, "增量构建");
    expect(mock.last("/evolution/insights/analyze")!.body.projectId).toBe("p1");
    expect(textIncludes(app, "范围：本项目")).toBe(true);

    await app.press("id:insight-scope-global-0");
    await app.press("id:insight-apply-0");
    await app.waitUntil(() => mock.count("/evolution/insights/apply") === 1, { timeout: 3000 });
    expect(mock.last("/evolution/insights/apply")!.body.findings[0].scope).toBe("global");
    expect(mock.last("/evolution/insights/apply")!.body.projectId).toBe("p1");

    await app.press("id:insights-scope-global");
    await app.press("id:evolution-insights-analyze");
    await app.waitUntil(
      () => mock.calls.filter((c) => c.route === "/evolution/insights/analyze").length >= 2,
      { timeout: 3000 },
    );
    const lastAnalyze = mock.last("/evolution/insights/analyze")!;
    expect(lastAnalyze.body.projectId).toBeUndefined();
  });
});
