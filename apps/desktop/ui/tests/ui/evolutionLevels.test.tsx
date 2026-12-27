import { describe, expect, test } from "nsh/test";
import { createForgeMock, type MockRoutes, openForge, textIncludes, waitText } from "../support/forgeMock";

const bundle = {
  id: "b1", candidate_id: "c1", target_id: "forge", revision: 1, status: "candidate",
  manifest_hash: "123456", label: "自举", version: "1", created_at: 1, updated_at: 1,
};

function proposal(id: string, kind: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    opportunity_id: null,
    target_kind: kind,
    target_id: kind === "skill" ? "my-skill" : null,
    baseline_revision: null,
    candidate_revision: null,
    hypothesis: "依据：" + id,
    proposed_change: { rule: "规则 " + id, ...extra },
    risk: "low",
    status: "candidate",
    revision: 1,
    created_at: 100,
    updated_at: 100,
  };
}

async function openEvolutionWith(routes: MockRoutes) {
  const mock = createForgeMock({
    bootstrap: { settings: { onboardingDone: true, projectId: null } },
    routes: {
      "/evolution/opportunities": { opportunities: [] },
      "/evolution/scan": { opportunities: [] },
      "/evolution/experiments": { experiments: [] },
      "/evolution/experiment/samples": { samples: [] },
      "/evolution/active": { active: [] },
      "/evolution/promotions": { promotions: [] },
      "/evolution/effectiveness": { rows: [] },
      "/evolution/code/active": { activeBundle: null, bundles: [], desktopUiActive: null, defaultRepo: "/tmp/forge-repo", defaultFixtureDir: "/tmp/fixture" },
      ...routes,
    },
  });
  const app = await openForge(mock);
  await waitText(app, "今天想让 Forge 做什么？");
  await app.press("id:settings-open");
  await app.waitFor("id:settings-tab-evolution");
  await app.press("id:settings-tab-evolution");
  await app.waitFor("id:evolution-level-overview");
  await app.waitFor("id:code-bootstrap-panel");
  return { mock, app };
}

describe("Evolution L1-L5 closed loop UI", () => {
  test("manual code patches reject missing files and send validated replacements", async () => {
    const { mock, app } = await openEvolutionWith({
      "/evolution/proposals": { proposals: [] },
      "/evolution/code/propose": { proposal: proposal("manual", "runtime_component"), proposalId: "manual" },
    });
    await app.press("id:code-manual-toggle");
    const input = "id:code-manual-json-input";
    await app.waitFor(input);
    await app.type(input, "{}");
    await app.press("id:code-manual-submit-btn");
    await waitText(app, "补丁需要至少一个文件");
    expect(app.value(input)).toBe("{}");
    await app.clear(input);
    await app.type(input, '{"files":[{"path":"src/a.ts","content":1}]}');
    await app.press("id:code-manual-submit-btn");
    await waitText(app, "需要非空的 path 和 content");
    expect(mock.count("/evolution/code/propose")).toBe(0);

    const files = [{ path: "apps/desktop/ui/src/a.ts", content: "export const n = 1" }];
    await app.clear(input);
    await app.type(input, JSON.stringify({ summary: "manual", code_patch: { files } }));
    await app.press("id:code-manual-submit-btn");
    await waitText(app, "已创建代码补丁提案");
    expect(mock.last("/evolution/code/propose")?.body).toMatchObject({ summary: "manual", files });
  });

  test("Lab builds and packages a desktop candidate without publishing it", async () => {
    let built = false;
    const mock = createForgeMock({
      bootstrap: { settings: { onboardingDone: true } },
      routes: {
        "/lab/candidates": { candidates: [{ id: "c1", status: "created", base_snapshot_id: "base", slot_path: "/lab/slots/c1", created_at: 1, updated_at: 1 }] },
        "/lab/releases": () => ({
          bundles: built ? [bundle] : [],
          active: [],
        }),
        "/lab/candidate/build": { jobId: "lab-job" },
        "/evolution/job/status": () => {
          built = true;
          return {
            id: "lab-job", kind: "build", proposalId: "c1", status: "completed", stage: "完成",
            result: { bundleId: "b1" }, progressLog: [], startedAt: 1, finishedAt: 2,
          };
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.waitFor("id:settings-tab-lab");
    await app.press("id:settings-tab-lab");
    await app.waitFor("id:lab-build-c1");
    await app.press("id:lab-build-c1");
    await app.waitFor("id:lab-promote-b1");
    expect(mock.last("/lab/candidate/build")?.body).toEqual({ candidate_id: "c1" });
    expect(mock.last("/evolution/job/status")?.body).toEqual({ jobId: "lab-job" });
    expect(mock.count("/lab/promote")).toBe(0);
  });

  test("level cards filter proposals and quick workflow config creates a proposal", async () => {
    let proposals = [
      proposal("p-l1", "knowledge"),
      proposal("p-l2", "workflow", { config: { pipeline: "quick" } }),
      proposal("p-l5", "runtime_component", {
        code_patch: {
          summary: "改进项目列表",
          files: [{ path: "apps/desktop/ui/ext/ui-native/src/history.rs", content: "fn x() {}\n" }],
        },
      }),
    ];
    const { mock, app } = await openEvolutionWith({
      "/evolution/proposals": () => ({ proposals }),
      "/evolution/propose_config": (body) => {
        const p = proposal("p-new-wf", body.target_kind, { config: body.config });
        proposals = [...proposals, p];
        return { proposal: p, proposalId: p.id };
      },
    });

    await app.waitFor("id:proposal-card-p-l1");
    await app.press("id:level-card-L2");
    await app.waitFor("id:level-detail-box");
    expect(textIncludes(app, "L2 · 技能 / 流程 SOP / 上下文策略")).toBe(true);
    // L5 card is filtered out under L2.
    await app.waitUntil(() => !app.shows("id:proposal-card-p-l5"), { timeout: 2000 });
    expect(app.shows("id:proposal-card-p-l5")).toBe(false);
    expect(app.shows("id:proposal-card-p-l2")).toBe(true);

    await app.press("id:level-quick-workflow");
    await app.waitUntil(() => mock.count("/evolution/propose_config") >= 1);
    expect(mock.last("/evolution/propose_config")?.body.target_kind).toBe("workflow");
    await app.press("id:level-filter-clear");
    await app.waitFor("id:proposal-card-p-new-wf");
  });

  test("normal proposal runs real replay endpoint and tracks background job", async () => {
    const p = proposal("p-replay", "skill", { skill_id: "my-skill", content: "# 检查\n先跑测试" });
    let completed = false;
    const { mock, app } = await openEvolutionWith({
      "/evolution/proposals": { proposals: [p] },
      "/evolution/experiment/replay": () => ({ jobId: "job-replay-1", status: "running" }),
      "/evolution/job/status": () =>
        completed
          ? { id: "job-replay-1", kind: "replay", proposalId: "p-replay", status: "completed", stage: "完成", progressLog: ["done"], result: {}, startedAt: 1, finishedAt: 2 }
          : { id: "job-replay-1", kind: "replay", proposalId: "p-replay", status: "running", stage: "运行 Pi 会话", progressLog: ["running"], startedAt: 1 },
    });
    await app.waitFor("id:replay-run-p-replay");
    completed = true;
    await app.press("id:replay-run-p-replay");
    await app.waitUntil(() => mock.count("/evolution/experiment/replay") === 1);
    expect(mock.last("/evolution/experiment/replay")?.body.proposal_id).toBe("p-replay");
    // Poller runs immediately and then every 1.5s; terminal completion triggers a refresh of proposals.
    await app.waitUntil(() => mock.count("/evolution/proposals") >= 2, { timeout: 6000 });
  });

  test("code patch proposal hides generic promote and runs build/promote/rollback via bundle routes", async () => {
    const codePatchPayload = {
      summary: "让项目列表显示运行时包版本",
      files: [{ path: "apps/desktop/ui/ext/ui-native/src/history.rs", content: "fn history() {}\n" }],
      diffs: [{ path: "apps/desktop/ui/ext/ui-native/src/history.rs", isNew: false, addedLines: 1, removedLines: 1, diff: "-fn old\n+fn history() {}\n" }],
      last_build: { success: true, exit_code: 0, duration_ms: 42000, stderr_tail: "Finished dev profile", sandboxed: true },
      desktop_ui_build: {
        success: true,
        exit_code: 0,
        duration_ms: 1200,
        artifacts: [{ name: "bundle.nshc", bytes: 4300000 }],
      },
      active_bundle_revision: undefined as number | undefined,
    };
    const baseProposal = proposal("p-code", "runtime_component", { code_patch: codePatchPayload });
    const target = { target_id: "forge", target_kind: "runtime_bundle" };
    const pointer = { ...target, scope_kind: "global", scope_id: "*", active_revision: 1, generation: 1, updated_at: 1 };
    let promoted = false;
    const { mock, app } = await openEvolutionWith({
      "/evolution/proposals": () => ({
        proposals: [
          promoted
            ? {
                ...baseProposal,
                status: "promoted",
                proposed_change: {
                  ...baseProposal.proposed_change,
                  code_patch: {
                    ...codePatchPayload,
                    active_bundle_revision: 1,
                    desktop_ui_hot_update: {
                      bundleId: "b-1",
                      revision: 1,
                      files: ["apps/desktop/ui/src/foo.tsx"],
                    },
                  },
                },
              }
            : baseProposal,
        ],
      }),
      "/evolution/code/build-eval": () => ({ jobId: "job-b1", status: "running" }),
      "/evolution/code/promote": () => {
        promoted = true;
        return {
          promotion: { ...target, id: "promo-1", decision: "promoted", created_at: 1 },
          pointer,
          bundle: { ...bundle, id: "b-1" },
          activationNotice: "已激活 Forge bundle rev 1。桌面开发宿主将重新加载。",
        };
      },
      "/evolution/code/rollback": () => {
        promoted = false;
        return {
          promotion: { ...target, id: "rb-1", decision: "rolled_back", created_at: 2 },
          pointer: { ...pointer, active_revision: 0, generation: 2 },
          activeBundle: null,
          activationNotice: "已回滚到上一个 Forge bundle 版本",
        };
      },
      "/evolution/job/status": () => ({
        id: "job-b1",
        kind: "code_build_eval",
        proposalId: "p-code",
        status: "completed",
        stage: "完成",
        progressLog: ["编译通过", "评测通过"],
        result: { bundleId: "b-1" },
        startedAt: 1,
        finishedAt: 2,
      }),
    });

    await app.waitFor("id:code-build-eval-p-code");
    // Generic promote must not exist for code patches.
    expect(app.shows("id:promote-p-code")).toBe(false);
    // Desktop UI build evidence is shown alongside the native module build.
    expect(app.shows("id:code-ui-build-row-p-code")).toBe(true);
    expect(textIncludes(app, "nsh build 通过")).toBe(true);

    // Build & eval button calls /evolution/code/build-eval.
    await app.press("id:code-build-eval-p-code");
    await app.waitUntil(() => mock.count("/evolution/code/build-eval") === 1);

    // Build is marked successful so promote button becomes enabled.
    await app.press("id:code-promote-btn-p-code");
    await app.waitFor("id:code-promote-confirm-p-code");
    await app.press("id:code-promote-confirm-p-code");
    await app.waitUntil(() => mock.count("/evolution/code/promote") === 1);
    expect(mock.last("/evolution/code/promote")?.body.proposalId).toBe("p-code");
    expect(typeof mock.last("/evolution/code/promote")?.body.overrideReason).toBe("string");
    await waitText(app, "桌面开发宿主将重新加载");
    await waitText(app, "已热更新桌面 UI · 1 文件");

    // Once promoted, the card offers rollback through /evolution/code/rollback.
    await app.waitFor("id:code-rollback-btn-p-code", { timeout: 5000 });
    await app.press("id:code-rollback-btn-p-code");
    await app.waitUntil(() => mock.count("/evolution/code/rollback") === 1);
    await waitText(app, "已回滚到上一个 Forge bundle 版本");
  });
});
