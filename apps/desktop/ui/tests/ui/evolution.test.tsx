import { describe, expect, test } from "nsh/test";
import {
  createForgeMock,
  type MockRoutes,
  proposal,
  evolutionRoutes,
  openForge,
  textIncludes,
  waitText,
} from "../support/forgeMock";

const EMPTY_EVOLUTION: MockRoutes = {
  "/evolution/opportunities": { opportunities: [] },
  "/evolution/proposals": { proposals: [] },
  "/evolution/experiments": { experiments: [] },
  "/evolution/active": { active: [] },
  "/evolution/promotions": { promotions: [] },
  "/evolution/effectiveness": { rows: [] },
  "/evolution/scan": { opportunities: [] },
};

async function openEvolution(routes: MockRoutes) {
  const mock = createForgeMock({ routes });
  const app = await openForge(mock);
  await waitText(app, "今天想让 Forge 做什么？");
  await app.press("id:settings-open");
  await app.waitFor("id:settings-tab-evolution");
  await app.press("id:settings-tab-evolution");
  await waitText(app, "扫描机会");
  return { mock, app };
}

describe("Evolution Center", () => {
  test("renders empty states and requests the evolution endpoints", async () => {
    const { mock, app } = await openEvolution(EMPTY_EVOLUTION);
    await waitText(app, "还没有改进机会");
    expect(textIncludes(app, "改进机会 (OPPORTUNITIES)")).toBe(true);
    expect(textIncludes(app, "配置与策略提案")).toBe(true);
    expect(textIncludes(app, "采纳效果与回滚")).toBe(true);
    expect(textIncludes(app, "还没有采纳记录")).toBe(true);
    expect(textIncludes(app, "没有生效中的版本指针")).toBe(true);
    expect(textIncludes(app, "暂无晋升记录")).toBe(true);
    expect(textIncludes(app, "0 条待处理机会 · 0 个待验证候选 · 0 个激活指针")).toBe(true);
    expect(mock.count("/evolution/opportunities")).toBeGreaterThan(0);
    expect(mock.count("/evolution/proposals")).toBeGreaterThan(0);
    expect(mock.count("/evolution/effectiveness")).toBeGreaterThan(0);
    // Empty opportunities trigger the one-time backfill scan.
    expect(mock.count("/evolution/scan")).toBeGreaterThan(0);
    expect(textIncludes(app, "读取进化中心失败")).toBe(false);
  });

  test("shows opportunities, proposals, experiment samples, effectiveness and promotions", async () => {
    const { app } = await openEvolution(evolutionRoutes());
    await waitText(app, "复用重复命令的结果");
    await waitText(app, "同一文件不重复整读");
    expect(app.shows("id:record-sample-exp-eval-1")).toBe(false);
    expect(app.shows("id:create-exp-prop-skill-1")).toBe(false);
    await app.press("id:exp-advanced-prop-config-1");
    await waitText(app, "f1 · baseline · 通过 · 1000 ms");
    expect(textIncludes(app, "点击按钮不会在你的代码上执行测试")).toBe(true);

    // Header summary and KPIs.
    expect(textIncludes(app, "2 条待处理机会 · 2 个待验证候选 · 3 个激活指针")).toBe(true);
    expect(textIncludes(app, "共 2 条 · 2 类")).toBe(true);
    expect(textIncludes(app, "20.0 秒")).toBe(true);
    expect(textIncludes(app, "已晋升 1 个")).toBe(true);
    expect(textIncludes(app, "1/2")).toBe(true);
    expect(textIncludes(app, "1 项变差，建议回滚")).toBe(true);

    // Opportunity groups with Chinese labels, confidence and avoided cost.
    expect(textIncludes(app, "重复命令")).toBe(true);
    expect(textIncludes(app, "累计 9 次")).toBe(true);
    expect(textIncludes(app, "置信 95%")).toBe(true);
    expect(textIncludes(app, "预计可省 18.0 秒")).toBe(true);
    expect(textIncludes(app, "重复读取文件")).toBe(true);
    expect(textIncludes(app, "预计可省 2.0 秒")).toBe(true);

    // Proposals: titles, Chinese target/status labels and draft source labels.
    expect(textIncludes(app, "规则提炼")).toBe(true);
    expect(textIncludes(app, "模型提炼")).toBe(true);
    expect(textIncludes(app, "上下文策略")).toBe(true);
    expect(textIncludes(app, "技能")).toBe(true);
    expect(textIncludes(app, "已晋升")).toBe(true);
    expect(textIncludes(app, "待验证")).toBe(true);
    expect(textIncludes(app, "可晋升")).toBe(true);
    expect(textIncludes(app, "被拒绝的候选")).toBe(true);
    expect(textIncludes(app, "f1 · candidate · 通过 · 800 ms")).toBe(true);

    // Actions: validated proposal offers "通过"; unvalidated offers the override path.
    expect(app.shows("id:promote-prop-config-1")).toBe(true);
    expect(app.shows("id:promote-prop-skill-1")).toBe(true);
    expect(app.shows("id:record-sample-exp-eval-1")).toBe(true);
    expect(app.shows("id:compare-exp-exp-eval-1")).toBe(true);
    // Skill and context_policy proposals have candidates; the promoted one has no action.
    expect(app.shows("id:promote-prop-knowledge-1")).toBe(false);
    expect(app.shows("id:promote-prop-rejected-1")).toBe(false);

    // Effectiveness rows.
    expect(textIncludes(app, "改善")).toBe(true);
    expect(textIncludes(app, "变差")).toBe(true);
    expect(textIncludes(app, "采纳前 1.00 次/观测运行（4/4） → 采纳后 0.20 次/观测运行（1/5） · -80%")).toBe(true);
    expect(textIncludes(app, "采纳前 0.50 次/观测运行（2/4） → 采纳后 2.50 次/观测运行（5/2） · +400%")).toBe(true);
    expect(textIncludes(app, "相关性指标而非严格因果证明")).toBe(true);
    expect(textIncludes(app, "建议回滚")).toBe(true);

    // Active revisions + promotions.
    expect(textIncludes(app, "当前 rev 1（上一版 1）· 第 2 代")).toBe(true);
    expect(textIncludes(app, "跳过验证")).toBe(true);
    expect(textIncludes(app, "实验样本 2")).toBe(true);
    // Knowledge pointers have no previous revision but can still be rolled back.
    expect(app.enabled("id:rollback-exp-auto-1")).toBe(true);
    expect(app.enabled("id:rollback-evolved-successful-strategy")).toBe(true);
    // Lab button hidden while no project is selected.
    expect(app.shows("id:to-lab-prop-skill-1")).toBe(false);
  });

  test("filter tabs narrow the proposal list", async () => {
    const { app } = await openEvolution(evolutionRoutes());
    await waitText(app, "复用重复命令的结果");

    await app.press("id:evolution-filter-pending");
    await waitText(app, "复用已验证的交付路径");
    await waitText(app, "收紧全局上下文预算");
    expect(app.shows("id:proposal-card-prop-knowledge-1")).toBe(false);
    expect(app.shows("id:proposal-card-prop-rejected-1")).toBe(false);
    expect(app.shows("id:proposal-card-prop-skill-1")).toBe(true);
    expect(app.shows("id:proposal-card-prop-config-1")).toBe(true);

    await app.press("id:evolution-filter-promoted");
    await app.waitUntil(() => !app.shows("id:proposal-card-prop-skill-1"));
    expect(app.shows("id:proposal-card-prop-knowledge-1")).toBe(true);
    expect(app.shows("id:proposal-card-prop-config-1")).toBe(false);

    await app.press("id:evolution-filter-closed");
    await waitText(app, "被拒绝的候选");
    expect(app.shows("id:proposal-card-prop-rejected-1")).toBe(true);
    expect(app.shows("id:proposal-card-prop-knowledge-1")).toBe(false);
    expect(app.shows("id:proposal-card-prop-skill-1")).toBe(false);

    await app.press("id:evolution-filter-all");
    await app.waitUntil(() => app.shows("id:proposal-card-prop-skill-1"));
    expect(app.shows("id:proposal-card-prop-rejected-1")).toBe(true);
    expect(app.shows("id:proposal-card-prop-knowledge-1")).toBe(true);
  });

  test("model toggle controls drafting mode and auto-evolve reports notices", async () => {
    const { mock, app } = await openEvolution(evolutionRoutes());
    await waitText(app, "复用重复命令的结果");
    expect(textIncludes(app, "模型提炼：开")).toBe(true);

    await app.press("id:evolution-use-model");
    await waitText(app, "模型提炼：关");
    await app.press("id:evolution-auto");
    await app.waitUntil(() => mock.count("/evolution/auto_evolve") >= 1);
    expect(mock.last("/evolution/auto_evolve")!.body).toEqual({ use_model: false, view_scope: "all" });
    await waitText(app, "本次没有生成新提案");

    // Model drafted proposals.
    mock.set("/evolution/auto_evolve", {
      report: { scanned_opportunities: 2, open_opportunities: 2, created_proposals: [{ ...proposal.skillUnvalidated, id: "p-new" }], skipped_kinds: [], skip_reasons: [] },
      drafts: 1,
      drafted_by: "llm",
      model_error: null,
    });
    await app.press("id:evolution-use-model");
    await waitText(app, "模型提炼：开");
    await app.press("id:evolution-auto");
    await waitText(app, "生成 1 个待审提案（模型提炼）");
    mock.set("/evolution/auto_evolve", {
      report: {
        scanned_opportunities: 2,
        open_opportunities: 2,
        created_proposals: [],
        skipped_kinds: ["k"],
        skip_reasons: [{ kind: "k", reason: "cooldown", detail: "cooling" }],
      },
      drafts: 0,
      drafted_by: "rule",
      model_error: null,
    });
    await app.press("id:evolution-auto");
    await waitText(app, "冷却期/无新观测 1 类");
    expect(mock.last("/evolution/auto_evolve")!.body).toEqual({ use_model: true, view_scope: "all" });

    // Model failure falls back to deterministic rules and reports it.
    mock.set("/evolution/auto_evolve", {
      report: { scanned_opportunities: 2, open_opportunities: 2, created_proposals: [], skipped_kinds: [], skip_reasons: [] },
      drafts: 0,
      drafted_by: "rule",
      model_error: "planner timed out",
    });
    await app.press("id:evolution-auto");
    await waitText(app, "本次没有生成新提案（模型回退：规则）");
  });

  test("validated promotion promotes directly while unvalidated requires a recorded override reason", async () => {
    const { mock, app } = await openEvolution(evolutionRoutes());
    await waitText(app, "复用重复命令的结果");

    // Validated proposal (experiment evaluated) → direct promote without force.
    await app.press("id:promote-prop-config-1");
    await app.waitUntil(() => mock.count("/evolution/promote") >= 1);
    const direct = mock.last("/evolution/promote")!.body;
    expect(direct.proposal_id).toBe("prop-config-1");
    expect(direct.approved_by).toBe("本地用户");
    expect(direct.force).toBeUndefined();
    await waitText(app, "已采纳生效");

    // Unvalidated proposal → review form prefilled with editable reason; clearing reason disables confirm.
    await app.press("id:promote-prop-skill-1");
    await app.waitFor("id:evolution-override-reason");
    expect(app.shows("id:evolution-override-reason")).toBe(true);
    expect(app.enabled("id:evolution-override-confirm")).toBe(true);
    expect(String(app.value("id:evolution-override-reason"))).toContain("人工审阅");
    await app.clear("id:evolution-override-reason");
    expect(app.enabled("id:evolution-override-confirm")).toBe(false);
    await app.type("id:evolution-override-reason", "reviewed manually");
    await app.waitUntil(() => app.value("id:evolution-override-reason") === "reviewed manually");
    expect(app.enabled("id:evolution-override-confirm")).toBe(true);
    await app.press("id:evolution-override-confirm");
    await app.waitUntil(() => mock.count("/evolution/promote") >= 2);
    const forced = mock.last("/evolution/promote")!.body;
    expect(forced.proposal_id).toBe("prop-skill-1");
    expect(forced.force).toBe(true);
    expect(forced.override_reason).toBe("reviewed manually");
    await waitText(app, "已采纳生效");
    expect(app.shows("id:evolution-override-reason")).toBe(false);

    // Cancel hides the override form without calling the backend.
    const promoteCalls = mock.count("/evolution/promote");
    await app.press("id:promote-prop-skill-1");
    await app.waitFor("id:evolution-override-reason");
    await app.press("id:evolution-override-cancel");
    await app.waitUntil(() => !app.shows("id:evolution-override-reason"));
    expect(mock.count("/evolution/promote")).toBe(promoteCalls);
  });

  test("rejecting a proposal calls /evolution/reject", async () => {
    const { mock, app } = await openEvolution(evolutionRoutes());
    await waitText(app, "复用已验证的交付路径");
    await app.press("id:reject-prop-skill-1");
    await app.waitUntil(() => mock.count("/evolution/reject") >= 1);
    expect(mock.last("/evolution/reject")!.body).toEqual({ proposal_id: "prop-skill-1" });
    await waitText(app, "已拒绝 proposal prop-ski");
  });

  test("records experiment samples and compares them", async () => {
    const { mock, app } = await openEvolution(evolutionRoutes());
    await app.press("id:exp-advanced-prop-config-1");
    await waitText(app, "f1 · baseline · 通过 · 1000 ms");

    await app.press("id:record-sample-exp-eval-1");
    await waitText(app, "保存样本");
    expect(app.value("id:evolution-sample-fixture")).toBe("f1");
    await app.press("id:evolution-sample-variant-candidate");
    await app.press("id:evolution-sample-passed");
    await app.type("id:evolution-sample-duration", "750");
    await app.waitUntil(() => app.value("id:evolution-sample-duration") === "750");
    await app.press("id:evolution-sample-save");
    await app.waitUntil(() => mock.count("/evolution/experiment/sample") >= 1);
    expect(mock.last("/evolution/experiment/sample")!.body).toEqual({
      experiment_id: "exp-eval-1",
      fixture_id: "f1",
      variant_id: "candidate",
      repetition: 0,
      execution_success: true,
      checks_passed: false,
      task_success: false,
      duration_ms: 750,
    });
    await waitText(app, "已记录 candidate 样本");

    await app.press("id:compare-exp-exp-eval-1");
    await app.waitUntil(() => mock.count("/evolution/experiment/compare") >= 1);
    const compare = mock.last("/evolution/experiment/compare")!.body;
    expect(compare.experiment_id).toBe("exp-eval-1");
    expect(compare.baseline).toBe("baseline");
    expect(compare.candidate).toBe("candidate");
    expect(compare.min_paired_samples).toBe(1);
    expect(compare.requires_approval).toBe(false);
    await waitText(app, "实验结果: Promote");
  });

  test("new experiment creation posts the proposal id", async () => {
    const { mock, app } = await openEvolution(evolutionRoutes());
    await waitText(app, "复用已验证的交付路径");
    await app.press("id:exp-advanced-prop-skill-1");
    await app.press("id:create-exp-prop-skill-1");
    await app.waitUntil(() => mock.count("/evolution/experiment/create") >= 1);
    const body = mock.last("/evolution/experiment/create")!.body;
    expect(body.proposal_id).toBe("prop-skill-1");
    expect(body.specification).toEqual({});
    await waitText(app, "已创建实验");
  });

  test("rollback works from active revisions and from a regressed effectiveness row", async () => {
    const { mock, app } = await openEvolution(evolutionRoutes());
    await waitText(app, "同一文件不重复整读");

    await app.press("id:rollback-exp-auto-1");
    await app.waitUntil(() => mock.count("/evolution/rollback") >= 1);
    expect(mock.last("/evolution/rollback")!.body).toEqual({
      target_kind: "knowledge",
      target_id: "exp-auto-1",
      approved_by: "本地用户",
      scope_mode: "global",
    });
    await waitText(app, "已回滚 knowledge:exp-auto-1");

    await app.press("id:effect-rollback-global");
    await app.waitUntil(() => mock.count("/evolution/rollback") >= 2);
    expect(mock.last("/evolution/rollback")!.body).toEqual({
      target_kind: "context_policy",
      target_id: "global",
      approved_by: "本地用户",
    });
    await waitText(app, "已回滚 context_policy:global");
  });

  test("rolls back a runtime_bundle active revision through the Lab rollback route", async () => {
    const { mock, app } = await openEvolution(
      evolutionRoutes({
        "/evolution/active": {
          active: [
            {
              target_kind: "runtime_bundle",
              target_id: "forge",
              scope_kind: "global",
              scope_id: "*",
              active_revision: 1,
              previous_revision: null,
              generation: 1,
              updated_at: 1_700_000_000_000,
            },
          ],
        },
        "/lab/candidates": { candidates: [] },
        "/lab/releases": { bundles: [], active: [] },
        "/lab/rollback": () => ({
          promotion: { id: "promo-rb-2", target_kind: "runtime_bundle", target_id: "forge", decision: "rolled_back", created_at: 2 },
          active: {
            target_kind: "runtime_bundle", target_id: "forge", active_revision: 0,
            scope_kind: "global", scope_id: "*", generation: 2, updated_at: 2,
          },
        }),
      }),
    );
    await waitText(app, "运行时包");
    expect(app.enabled("id:rollback-forge")).toBe(true);
    await app.press("id:rollback-forge");
    await app.waitUntil(() => mock.count("/lab/rollback") >= 1);
    expect(mock.last("/lab/rollback")!.body).toEqual({ target: "forge", approved_by: "本地用户" });
    await waitText(app, "已回滚发布 forge");
  });

  test("sends a proposal to the Lab using the selected project workspace", async () => {
    const project = {
      id: "proj-1",
      name: "Forge",
      root: "/tmp/forge-project",
      createdAt: 1_700_000_000_000,
      updatedAt: 1_700_000_000_000,
    };
    const mock = createForgeMock({
      bootstrap: { projects: [project], settings: { projectId: "proj-1" } },
      routes: {
        ...evolutionRoutes(),
        "/evolution/send_to_lab": {
          candidate: {
            id: "labcand-12345678", status: "created", base_snapshot_id: "base",
            slot_path: "/tmp/lab/slot", created_at: 1, updated_at: 1,
          },
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.waitFor("id:settings-tab-evolution");
    await app.press("id:settings-tab-evolution");
    await waitText(app, "复用已验证的交付路径");
    await waitText(app, "送入实验室");
    expect(app.shows("id:to-lab-prop-skill-1")).toBe(true);
    await app.press("id:to-lab-prop-skill-1");
    await app.waitUntil(() => mock.count("/evolution/send_to_lab") >= 1);
    expect(mock.last("/evolution/send_to_lab")!.body).toEqual({
      proposal_id: "prop-skill-1",
      workspace: "/tmp/forge-project",
    });
    await waitText(app, "已创建 Lab 候选 labcand-");
  });
});
