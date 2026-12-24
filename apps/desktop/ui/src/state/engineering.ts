import { signal } from "nsh";
import { api } from "../api";
import { DEFAULT_OVERRIDE_REASON, summarizeSkipReasons } from "../lib/evolutionPlan";
import {
  defaultScopeModeOf,
  findingScopeMode,
  isProjectBindableKind,
  type EvolutionViewScope,
  type ScopeMode,
} from "../lib/evolutionScope";
import type { StoreCore } from "./core";
import type {
  ActiveRevision,
  CodeSymbol,
  EvolutionEffectivenessRow,
  EvolutionExperiment,
  EvolutionInsightApplyResult,
  EvolutionInsightsResult,
  EvolutionOpportunity,
  EvolutionProposal,
  EvolutionSampleRecord,
  FabricSnapshot,
  GraphContextResponse,
  GraphImpactResponse,
  GraphSearchResponse,
  LabCandidate,
  LayerDiffResponse,
  PromotionRecord,
  RuntimeBundle,
  WorkspaceLayer,
} from "../types";

/** Local-first app: the person at the machine is the approver of every promotion. */
const LOCAL_APPROVER = "本地用户";

export interface EvolutionJobState {
  id: string;
  kind: string;
  proposalId: string;
  status: "running" | "completed" | "failed" | string;
  stage: string;
  progressLog: string[];
  result?: Record<string, unknown> | null;
  error?: string | null;
  startedAt: number;
  finishedAt?: number | null;
}

/** State and actions for Fabric workspace, Graph, Evolution Center and Lab. */
export function createEngineering(core: StoreCore) {
  const snapshots = signal<FabricSnapshot[]>([]);
  const layers = signal<WorkspaceLayer[]>([]);
  const selectedLayerId = signal<string | null>(null);
  const layerDiff = signal<LayerDiffResponse | null>(null);
  const fabricBusy = signal(false);

  const graphQuery = signal("");
  const graphResults = signal<CodeSymbol[]>([]);
  const graphResultsTruncated = signal(false);
  const graphListBusy = signal(false);
  const graphContext = signal<GraphContextResponse | null>(null);
  const graphImpact = signal<GraphImpactResponse | null>(null);
  const graphTab = signal<"context" | "impact">("context");
  const graphDepth = signal("2");
  const graphBusy = signal(false);
  let graphSearchTimer: number | undefined;
  let graphSearchSeq = 0;
  let graphContextSeq = 0;
  let graphImpactSeq = 0;

  const opportunities = signal<EvolutionOpportunity[]>([]);
  const proposals = signal<EvolutionProposal[]>([]);
  const experiments = signal<EvolutionExperiment[]>([]);
  const activeRevisions = signal<ActiveRevision[]>([]);
  const promotions = signal<PromotionRecord[]>([]);
  const effectiveness = signal<EvolutionEffectivenessRow[]>([]);
  const experimentSamples = signal<Record<string, EvolutionSampleRecord[]>>({});
  const evolutionFilter = signal<"all" | "pending" | "promoted" | "closed">("all");
  const evolutionUseModel = signal(true);
  const evolutionOverrideTarget = signal<string | null>(null);
  const evolutionOverrideReason = signal("");
  const evolutionSelectedId = signal<string | null>(null);
  const evolutionSampleDraft = signal<
    { experimentId: string; fixture: string; variant: string; passed: boolean; durationMs: string } | null
  >(null);
  const evolutionBusy = signal(false);
  const evolutionInsights = signal<EvolutionInsightsResult | null>(null);
  const evolutionInsightsBusy = signal(false);
  const evolutionInsightsApplied = signal<Record<number, string>>({});
  const evolutionViewScope = signal<EvolutionViewScope>("project");
  const insightsScope = signal<ScopeMode>("project");
  const insightScopeOverrides = signal<Record<number, ScopeMode>>({});

  const labCandidates = signal<LabCandidate[]>([]);
  const labBundles = signal<RuntimeBundle[]>([]);
  const labActive = signal<ActiveRevision[]>([]);
  const labBusy = signal(false);

  const projectId = () => (core.project() ? core.project()!.id : undefined);
  const effectiveViewScope = (): EvolutionViewScope =>
    evolutionViewScope() === "project" && projectId() ? "project" : "all";
  const viewScopeQuery = (): Record<string, unknown> => ({
    project_id: projectId(),
    view_scope: effectiveViewScope(),
  });

  const loadFabric = async () => {
    try {
      const [snapRes, layerRes] = await Promise.all([
        api("/fabric/snapshots", { project_id: projectId(), limit: 100 }),
        api("/fabric/layers", { limit: 100 }),
      ]);
      snapshots.set(snapRes.snapshots || []);
      layers.set(layerRes.layers || []);
      const selected = selectedLayerId();
      if (selected && !(layerRes.layers || []).some((l: WorkspaceLayer) => l.id === selected)) {
        selectedLayerId.set(null);
        layerDiff.set(null);
      }
    } catch (err) {
      core.setNotice("读取 Fabric 失败: " + String(err));
    }
  };

  const selectLayer = async (layerId: string) => {
    selectedLayerId.set(layerId);
    try {
      const res = await api("/fabric/layer/diff", { layer_id: layerId });
      layerDiff.set(res as LayerDiffResponse);
    } catch (err) {
      layerDiff.set(null);
      core.setNotice("读取层差异失败: " + String(err));
    }
  };

  const forkLayer = async (snapshotId: string) => {
    if (fabricBusy()) return;
    fabricBusy.set(true);
    try {
      const res = await api("/fabric/layer/fork", { snapshot_id: snapshotId, owner: "ui" });
      if (res.layer && res.layer.id) {
        selectedLayerId.set(res.layer.id);
        await loadFabric();
        await selectLayer(res.layer.id);
        core.setNotice("已创建工作层 " + String(res.layer.id).slice(0, 8));
      }
    } catch (err) {
      core.setNotice("创建工作层失败: " + String(err));
    } finally {
      fabricBusy.set(false);
    }
  };

  const writeLayerFile = async (layerId: string, path: string, content: string) => {
    if (fabricBusy()) return;
    fabricBusy.set(true);
    try {
      await api("/fabric/layer/write", { layer_id: layerId, path, content });
      await loadFabric();
      await selectLayer(layerId);
      core.setNotice("已写入层文件 " + path);
    } catch (err) {
      core.setNotice("写入层文件失败: " + String(err));
    } finally {
      fabricBusy.set(false);
    }
  };

  const materializeLayer = async (layerId: string) => {
    if (fabricBusy()) return;
    fabricBusy.set(true);
    try {
      const res = await api("/fabric/materialize", { layer_id: layerId });
      const root = res.materialized ? res.materialized.root : "";
      core.setNotice("已物化到 " + root);
      await loadFabric();
    } catch (err) {
      core.setNotice("物化失败: " + String(err));
    } finally {
      fabricBusy.set(false);
    }
  };

  const graphWorkspace = () => (core.project() ? core.project()!.root : "");

  const searchGraphSymbols = async () => {
    if (graphSearchTimer !== undefined) {
      clearTimeout(graphSearchTimer);
      graphSearchTimer = undefined;
    }
    const root = graphWorkspace();
    if (!root) {
      graphResults.set([]);
      graphResultsTruncated.set(false);
      return;
    }
    const seq = ++graphSearchSeq;
    graphListBusy.set(true);
    try {
      const res = (await api("/graph/search", {
        workspace: root,
        query: graphQuery().trim(),
        limit: 80,
      })) as GraphSearchResponse;
      if (seq !== graphSearchSeq || graphWorkspace() !== root) return;
      graphResults.set(res.symbols || []);
      graphResultsTruncated.set(!!res.truncated);
    } catch (err) {
      if (seq === graphSearchSeq) core.setNotice("搜索符号失败: " + String(err));
    } finally {
      if (seq === graphSearchSeq) graphListBusy.set(false);
    }
  };

  const setGraphQuery = (value: string) => {
    graphQuery.set(value);
    if (graphSearchTimer !== undefined) clearTimeout(graphSearchTimer);
    graphSearchTimer = setTimeout(() => {
      graphSearchTimer = undefined;
      void searchGraphSymbols();
    }, 250);
  };

  const loadGraphSymbols = () => searchGraphSymbols();

  const runGraphImpact = async () => {
    const root = graphWorkspace();
    const symbol = (graphContext()?.context.results || [])[0]?.symbol;
    if (!root || !symbol) return;
    const contextSeq = graphContextSeq;
    const seq = ++graphImpactSeq;
    graphBusy.set(true);
    try {
      const res = (await api("/graph/impact", {
        workspace: root,
        symbol: symbol.name,
        depth: Number(graphDepth()) || 2,
      })) as GraphImpactResponse;
      if (contextSeq !== graphContextSeq || seq !== graphImpactSeq || graphWorkspace() !== root) return;
      graphImpact.set(res);
    } catch (err) {
      if (contextSeq === graphContextSeq && seq === graphImpactSeq) core.setNotice("影响分析失败: " + String(err));
    } finally {
      if (contextSeq === graphContextSeq && seq === graphImpactSeq) graphBusy.set(false);
    }
  };

  const selectGraphSymbol = async (name: string) => {
    const root = graphWorkspace();
    const symbol = name.trim();
    if (!root || !symbol) return;
    const seq = ++graphContextSeq;
    graphBusy.set(true);
    graphImpact.set(null);
    try {
      const res = (await api("/graph/context", {
        workspace: root,
        symbols: [symbol],
        depth: 1,
        max_tokens: 6000,
      })) as GraphContextResponse;
      if (seq !== graphContextSeq || graphWorkspace() !== root) return;
      graphContext.set(res);
    } catch (err) {
      if (seq === graphContextSeq) core.setNotice("查询代码图失败: " + String(err));
    } finally {
      if (seq === graphContextSeq) graphBusy.set(false);
    }
    if (seq === graphContextSeq && graphTab() === "impact" && graphContext()?.context.results?.[0]) {
      void runGraphImpact();
    }
  };

  const setGraphTab = (tab: "context" | "impact") => {
    graphTab.set(tab);
    if (tab === "impact" && !graphImpact()) void runGraphImpact();
  };

  const setGraphDepth = (value: string) => {
    graphDepth.set(value);
    if (graphTab() === "impact" && graphContext()?.context.results?.[0]) void runGraphImpact();
  };

  const resetGraph = () => {
    if (graphSearchTimer !== undefined) {
      clearTimeout(graphSearchTimer);
      graphSearchTimer = undefined;
    }
    graphSearchSeq += 1;
    graphContextSeq += 1;
    graphImpactSeq += 1;
    graphQuery.set("");
    graphResults.set([]);
    graphResultsTruncated.set(false);
    graphContext.set(null);
    graphImpact.set(null);
    graphTab.set("context");
    graphBusy.set(false);
    graphListBusy.set(false);
  };

  const loadEvolution = async () => {
    try {
      const [opps, props, exps, active, promos, eff] = await Promise.all([
        api("/evolution/opportunities", { limit: 100, ...viewScopeQuery() }),
        api("/evolution/proposals", { limit: 100, ...viewScopeQuery() }),
        api("/evolution/experiments", { limit: 100 }),
        api("/evolution/active", viewScopeQuery()),
        api("/evolution/promotions", { limit: 100, ...viewScopeQuery() }),
        api("/evolution/effectiveness", { limit: 100, ...viewScopeQuery() }),
      ]);
      let loadedOpportunities = opps.opportunities || [];
      if (loadedOpportunities.length === 0) {
        // Backfill observations from completed historical runs and aggregate them
        // automatically the first time the Evolution Center opens.
        try {
          const scannedRes = await api("/evolution/scan", viewScopeQuery());
          loadedOpportunities = scannedRes.opportunities || [];
        } catch {
          // keep the empty list; the explicit scan button surfaces errors
        }
      }
      const loadedExperiments: EvolutionExperiment[] = exps.experiments || [];
      const sampleMap: Record<string, EvolutionSampleRecord[]> = {};
      const sampleResults = await Promise.all(
        loadedExperiments.slice(0, 40).map((exp) =>
          api("/evolution/experiment/samples", { experiment_id: exp.id }).catch(() => ({ samples: [] })),
        ),
      );
      loadedExperiments.slice(0, 40).forEach((exp, index) => {
        sampleMap[exp.id] = sampleResults[index].samples || [];
      });
      const loadedProposals: EvolutionProposal[] = props.proposals || [];
      opportunities.set(loadedOpportunities);
      proposals.set(loadedProposals);
      const selectedProposal = evolutionSelectedId();
      if (!selectedProposal || !loadedProposals.some((item) => item.id === selectedProposal)) {
        evolutionSelectedId.set(loadedProposals.length > 0 ? loadedProposals[0].id : null);
      }
      experiments.set(loadedExperiments);
      activeRevisions.set(active.active || []);
      promotions.set(promos.promotions || []);
      effectiveness.set(eff.rows || []);
      experimentSamples.set(sampleMap);
      void loadCodeBootstrap();
    } catch (err) {
      core.setNotice("读取进化中心失败: " + String(err));
    }
  };

  const selectEvolutionProposal = (id: string | null) => {
    evolutionSelectedId.set(id);
  };

  const setEvolutionViewScope = (scope: EvolutionViewScope) => {
    evolutionViewScope.set(scope);
  };

  const setInsightsScope = (scope: ScopeMode) => {
    insightsScope.set(scope);
  };

  const insightScopeModeOf = (index: number): ScopeMode => {
    const ov = insightScopeOverrides()[index];
    const result = evolutionInsights();
    const finding = result ? result.findings[index] : null;
    const base: ScopeMode = ov || (finding ? findingScopeMode(finding) : "project");
    return base === "project" && !projectId() ? "global" : base;
  };

  const setInsightScope = (index: number, mode: ScopeMode) => {
    insightScopeOverrides.update((m) => ({ ...m, [index]: mode }));
  };

  const scanOpportunities = async () => {
    if (evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      const res = await api("/evolution/scan", viewScopeQuery());
      core.setNotice("已扫描 " + String((res.opportunities || []).length) + " 个改进机会");
      // Scanning rewrites opportunities, so proposals/experiments read after it
      // must come from the same pass instead of a stale list.
      await loadEvolution();
    } catch (err) {
      core.setNotice("扫描失败: " + String(err));
    } finally {
      evolutionBusy.set(false);
    }
  };

  const autoEvolve = async () => {
    if (evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      const res = await api("/evolution/auto_evolve", { use_model: evolutionUseModel(), ...viewScopeQuery() });
      const created = res.report?.created_proposals?.length ?? 0;
      const byModel = res.drafted_by === "llm";
      const fallback = res.model_error ? "（模型回退：规则）" : "";
      const skipNote = summarizeSkipReasons(res.report);
      core.setNotice(
        created > 0
          ? `生成 ${created} 个待审提案${byModel ? "（模型提炼）" : fallback || "（规则提炼）"}${skipNote}`
          : `本次没有生成新提案${fallback}${skipNote || "（同类已有活跃提案、冷却期内或信号未达阈值）"}`,
      );
      await loadEvolution();
    } catch (err) {
      core.setNotice("自动进化失败: " + String(err));
    } finally {
      evolutionBusy.set(false);
    }
  };

  const analyzeEvolutionInsights = async () => {
    if (evolutionInsightsBusy()) return;
    evolutionInsightsBusy.set(true);
    try {
      const pid = projectId();
      const scope: ScopeMode = insightsScope() === "project" && pid ? "project" : "global";
      const res = await api("/evolution/insights/analyze", {
        limit: 20,
        projectId: scope === "project" ? pid : undefined,
      });
      evolutionInsights.set({
        summary: String(res.summary || ""),
        findings: res.findings || [],
        analyzed: res.analyzed || { runs: 0, missions: 0, observations: 0, truncated: false },
        generatedAt: Number(res.generatedAt || 0),
      });
      evolutionInsightsApplied.set({});
      insightScopeOverrides.set({});
      core.setNotice(
        (res.findings || []).length > 0
          ? `AI 分析了${scope === "project" ? "当前项目" : "全部项目"}历史任务，给出 ${(res.findings || []).length} 条优化建议`
          : "AI 分析完成，但没有给出具体建议",
      );
    } catch (err) {
      core.setNotice("AI 分析历史任务失败: " + String(err));
    } finally {
      evolutionInsightsBusy.set(false);
    }
  };

  const applyEvolutionInsight = async (index: number) => {
    const result = evolutionInsights();
    const finding = result ? result.findings[index] : null;
    if (!finding || evolutionInsightsBusy()) return;
    evolutionInsightsBusy.set(true);
    try {
      const res = (await api("/evolution/insights/apply", {
        findings: [{ ...finding, scope: insightScopeModeOf(index) }],
        projectId: projectId(),
      })) as EvolutionInsightApplyResult;
      const created = res.created || [];
      const skipped = res.skipped || [];
      if (created.length > 0) {
        const first = created[0];
        evolutionInsightsApplied.update((m) => ({ ...m, [index]: first.id }));
        core.setNotice("已生成待审提案：" + (first.title || finding.title));
        selectEvolutionProposal(first.id);
        await loadEvolution();
      } else {
        core.setNotice("未生成提案：" + (skipped[0] ? skipped[0].reason : "未知原因"));
      }
    } catch (err) {
      core.setNotice("生成提案失败: " + String(err));
    } finally {
      evolutionInsightsBusy.set(false);
    }
  };

  const applyAllEvolutionInsights = async () => {
    const result = evolutionInsights();
    if (!result || evolutionInsightsBusy()) return;
    const applied = evolutionInsightsApplied();
    const pending = result.findings
      .map((finding, index) => ({ finding, index }))
      .filter((row) => !applied[row.index]);
    if (pending.length === 0) return;
    evolutionInsightsBusy.set(true);
    try {
      const res = (await api("/evolution/insights/apply", {
        findings: pending.map((row) => ({ ...row.finding, scope: insightScopeModeOf(row.index) })),
        projectId: projectId(),
      })) as EvolutionInsightApplyResult;
      const created = res.created || [];
      const skipped = res.skipped || [];
      evolutionInsightsApplied.update((m) => {
        const next = { ...m };
        created.forEach((item, i) => {
          const idx = item.index !== undefined && item.index !== null ? item.index : pending[i]?.index;
          if (idx !== undefined) next[idx] = item.id;
        });
        return next;
      });
      const skipNote = skipped.length > 0 ? `，${skipped.length} 条跳过（${skipped[0].reason}）` : "";
      core.setNotice(`已生成 ${created.length} 个待审提案${skipNote}`);
      if (created.length > 0) selectEvolutionProposal(created[0].id);
      await loadEvolution();
    } catch (err) {
      core.setNotice("生成提案失败: " + String(err));
    } finally {
      evolutionInsightsBusy.set(false);
    }
  };

  const clearEvolutionInsights = () => {
    evolutionInsights.set(null);
    evolutionInsightsApplied.set({});
  };

  const promoteProposal = async (
    proposalId: string,
    force?: boolean,
    reason?: string,
    scopeMode?: "project" | "global",
  ) => {
    if (evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      const payload: Record<string, unknown> = {
        proposal_id: proposalId,
        approved_by: LOCAL_APPROVER,
        project_id: core.project() ? core.project()!.id : undefined,
      };
      if (force) {
        payload.force = true;
        payload.override_reason = reason || evolutionOverrideReason();
      }
      const targetProposal = proposals().find((p) => p.id === proposalId);
      const resolvedMode =
        scopeMode ||
        (targetProposal && isProjectBindableKind(targetProposal.target_kind)
          ? defaultScopeModeOf(targetProposal)
          : "global");
      payload.scope_mode = resolvedMode;
      const res = await api("/evolution/promote", payload);
      const record = res.promotion || {};
      const scopeText = res.active?.scope_kind === "project" ? " · 作用域：本项目" : " · 作用域：全局";
      core.setNotice(
        "已采纳生效（" + String(record.target_kind || "proposal") + " " + proposalId.slice(0, 8) + "）" +
          (force ? " · 人工审阅采纳，下一次运行开始应用" : " · 下一次运行开始应用") +
          scopeText,
      );
      evolutionOverrideTarget.set(null);
      evolutionOverrideReason.set("");
      await loadEvolution();
    } catch (err) {
      const message = String(err);
      if (message.includes("PROPOSAL_NOT_VALIDATED")) {
        evolutionOverrideTarget.set(proposalId);
        evolutionOverrideReason.set(evolutionOverrideReason() || DEFAULT_OVERRIDE_REASON);
        core.setNotice("该提案尚无对照实验证据：可直接在审阅确认框中采纳（记录原因）");
      } else {
        core.setNotice("晋升失败: " + message);
      }
    } finally {
      evolutionBusy.set(false);
    }
  };

  const beginOverride = (proposalId: string) => {
    evolutionOverrideTarget.set(proposalId);
    evolutionOverrideReason.set(DEFAULT_OVERRIDE_REASON);
  };
  const cancelOverride = () => {
    evolutionOverrideTarget.set(null);
    evolutionOverrideReason.set("");
  };

  const sendProposalToLab = async (proposalId: string) => {
    if (evolutionBusy()) return;
    const project = core.project();
    if (!project) {
      core.setNotice("先在对话页选择项目，再把候选送入实验室");
      return;
    }
    evolutionBusy.set(true);
    try {
      const res = await api("/evolution/send_to_lab", {
        proposal_id: proposalId,
        workspace: project.root,
      });
      const candidateId = String(res.candidate?.id || "");
      core.setNotice("已创建 Lab 候选 " + candidateId.slice(0, 8) + "，可在提案详情中构建与评测");
      await loadEvolution();
    } catch (err) {
      core.setNotice("送入实验室失败: " + String(err));
    } finally {
      evolutionBusy.set(false);
    }
  };

  const createEvolutionExperiment = async (proposalId: string) => {
    if (evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      const res = await api("/evolution/experiment/create", { proposal_id: proposalId, specification: {} });
      const experimentId = res.experiment?.id;
      core.setNotice("已创建实验 " + String(experimentId || "").slice(0, 8));
      if (experimentId) {
        evolutionSampleDraft.set({
          experimentId,
          fixture: "f1",
          variant: "baseline",
          passed: true,
          durationMs: "",
        });
      }
      await loadEvolution();
    } catch (err) {
      core.setNotice("创建实验失败: " + String(err));
    } finally {
      evolutionBusy.set(false);
    }
  };

  const beginEvolutionSample = (experimentId: string) => {
    evolutionSampleDraft.set({
      experimentId,
      fixture: "f1",
      variant: "baseline",
      passed: true,
      durationMs: "",
    });
  };
  const updateEvolutionSampleDraft = (
    patch: Partial<{ experimentId: string; fixture: string; variant: string; passed: boolean; durationMs: string }>,
  ) => {
    const current = evolutionSampleDraft();
    if (!current) return;
    evolutionSampleDraft.set({ ...current, ...patch });
  };
  const cancelEvolutionSample = () => evolutionSampleDraft.set(null);
  const recordEvolutionSample = async () => {
    const draft = evolutionSampleDraft();
    if (!draft || evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      const passed = draft.passed;
      await api("/evolution/experiment/sample", {
        experiment_id: draft.experimentId,
        fixture_id: draft.fixture.trim() || "f1",
        variant_id: draft.variant,
        repetition: 0,
        execution_success: true,
        checks_passed: passed,
        task_success: passed,
        duration_ms: Number(draft.durationMs) > 0 ? Number(draft.durationMs) : 0,
      });
      core.setNotice("已记录 " + draft.variant + " 样本");
      evolutionSampleDraft.set(null);
      await loadEvolution();
    } catch (err) {
      core.setNotice("记录样本失败: " + String(err));
    } finally {
      evolutionBusy.set(false);
    }
  };

  const compareEvolutionExperiment = async (experimentId: string) => {
    if (evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      const res = await api("/evolution/experiment/compare", {
        experiment_id: experimentId,
        baseline: "baseline",
        candidate: "candidate",
        min_paired_samples: 1,
        requires_approval: false,
      });
      const decision = res.comparison?.decision || "unknown";
      core.setNotice("实验结果: " + String(decision));
      await loadEvolution();
    } catch (err) {
      core.setNotice("对比实验失败: " + String(err));
    } finally {
      evolutionBusy.set(false);
    }
  };

  const rejectProposal = async (proposalId: string) => {
    if (evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      await api("/evolution/reject", { proposal_id: proposalId });
      core.setNotice("已拒绝 proposal " + proposalId.slice(0, 8));
      await loadEvolution();
    } catch (err) {
      core.setNotice("拒绝失败: " + String(err));
    } finally {
      evolutionBusy.set(false);
    }
  };

  const rollbackTarget = async (targetKind: string, targetId: string, scopeMode?: "project" | "global") => {
    if (evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      await api("/evolution/rollback", {
        target_kind: targetKind,
        target_id: targetId,
        approved_by: LOCAL_APPROVER,
        scope_mode: scopeMode,
        project_id: projectId(),
      });
      core.setNotice("已回滚 " + targetKind + ":" + targetId);
      await loadEvolution();
    } catch (err) {
      core.setNotice("回滚失败: " + String(err));
    } finally {
      evolutionBusy.set(false);
    }
  };

  const loadLab = async () => {
    try {
      const [candidates, releases] = await Promise.all([
        api("/lab/candidates", { limit: 100 }),
        api("/lab/releases", { limit: 100 }),
      ]);
      labCandidates.set(candidates.candidates || []);
      labBundles.set(releases.bundles || []);
      labActive.set(releases.active || []);
    } catch (err) {
      core.setNotice("读取实验室失败: " + String(err));
    }
  };

  // -------------------------------------------------------------------------
  // L2 real replay + L5 self-bootstrap jobs (polled via /evolution/job/status)
  // -------------------------------------------------------------------------
  const evolutionJobs = signal<Record<string, EvolutionJobState>>({});
  const evolutionLevelFilter = signal<string>("all");
  const codeActiveBundle = signal<RuntimeBundle | null>(null);
  const codeBundles = signal<RuntimeBundle[]>([]);
  const codeDesktopUiActive = signal<Record<string, unknown> | null>(null);
  const defaultForgeRepo = signal<string>("");
  const defaultReplayFixtureDir = signal<string>("");
  const codeNotice = signal<string>("");
  const jobTimers = new Map<string, ReturnType<typeof setInterval>>();

  const loadCodeBootstrap = async () => {
    try {
      const [activeRes, fixRes] = await Promise.all([
        api("/evolution/code/active", {}),
        api("/evolution/fixtures/default", {}).catch(() => ({ defaultFixtureDir: "" })),
      ]);
      codeActiveBundle.set(activeRes.activeBundle || null);
      codeBundles.set(activeRes.bundles || []);
      codeDesktopUiActive.set(activeRes.desktopUiActive || null);
      if (activeRes.defaultRepo) defaultForgeRepo.set(String(activeRes.defaultRepo));
      if (fixRes.defaultFixtureDir) defaultReplayFixtureDir.set(String(fixRes.defaultFixtureDir));
    } catch {
      // non-fatal
    }
  };

  const trackEvolutionJob = (jobId: string, label: string) => {
    if (!jobId) return;
    const poll = async () => {
      try {
        const job: EvolutionJobState = await api("/evolution/job/status", { jobId });
        evolutionJobs.set({ ...evolutionJobs(), [jobId]: job });
        if (job.status !== "running") {
          clearInterval(jobTimers.get(jobId));
          jobTimers.delete(jobId);
          await loadEvolution();
          if (String(job.kind || "").startsWith("code_")) {
            await loadCodeBootstrap();
          }
          const createdPid = job.result && typeof job.result === "object" ? (job.result as Record<string, unknown>).proposalId : undefined;
          if (job.status === "completed" && typeof createdPid === "string" && createdPid) {
            evolutionLevelFilter.set("all");
            evolutionSelectedId.set(createdPid);
          }
          if (job.status === "completed") {
            core.setNotice(label + " 完成");
          } else {
            core.setNotice(label + " 失败：" + String(job.error || "").slice(0, 200));
          }
        }
      } catch {
        clearInterval(jobTimers.get(jobId));
        jobTimers.delete(jobId);
      }
    };
    void poll();
    const t = setInterval(() => void poll(), 1500);
    jobTimers.set(jobId, t);
  };

  const startReplayExperiment = async (proposalId: string, fixtureDir?: string, repetitions?: number) => {
    try {
      const res = await api("/evolution/experiment/replay", {
        proposal_id: proposalId,
        fixtureDir: fixtureDir && fixtureDir.trim() ? fixtureDir.trim() : undefined,
        repetitions: repetitions || 1,
      });
      core.setNotice("已启动真实回放对照实验（后台执行，结果自动写入样本账本）");
      trackEvolutionJob(String(res.jobId || ""), "真实回放对照实验");
    } catch (err) {
      core.setNotice("启动回放实验失败：" + String(err));
    }
  };

  const draftCodePatch = async (input: {
    instruction: string;
    proposalId?: string;
    targetPaths?: string[];
    forgeRepo?: string;
    modelRef?: string;
  }) => {
    try {
      const res = await api("/evolution/code/draft", {
        instruction: input.instruction,
        proposalId: input.proposalId,
        targetPaths: input.targetPaths && input.targetPaths.length ? input.targetPaths : undefined,
        forgeRepo: input.forgeRepo || undefined,
        modelRef: input.modelRef || undefined,
      });
      codeNotice.set("代码补丁草稿已启动：模型将先选文件、读取真实源码后生成完整替换补丁");
      trackEvolutionJob(String(res.jobId || ""), "生成代码补丁");
    } catch (err) {
      codeNotice.set("启动代码补丁草稿失败：" + String(err));
    }
  };

  const proposeCodePatch = async (input: {
    summary: string;
    hypothesis?: string;
    forgeRepo?: string;
    codePatchText?: string;
    files?: Array<{ path: string; content: string }>;
  }) => {
    try {
      let files = input.files;
      if (!files && input.codePatchText && input.codePatchText.trim()) {
        const parsed = JSON.parse(input.codePatchText);
        files = parsed.files || parsed.code_patch?.files || (Array.isArray(parsed) ? parsed : undefined);
      }
      const res = await api("/evolution/code/propose", {
        summary: input.summary,
        hypothesis: input.hypothesis || input.summary,
        forgeRepo: input.forgeRepo || undefined,
        files,
      });
      const pid = String(res.proposalId || "");
      if (pid) evolutionSelectedId.set(pid);
      codeNotice.set("已创建代码补丁提案，可在下方查看 diff 并执行沙箱构建与评测");
      await loadEvolution();
      return pid;
    } catch (err) {
      codeNotice.set("创建代码补丁提案失败：" + String(err));
      return null;
    }
  };

  const startCodeBuildEval = async (proposalId: string, forgeRepo?: string) => {
    try {
      const res = await api("/evolution/code/build-eval", {
        proposalId,
        forgeRepo: forgeRepo || undefined,
      });
      trackEvolutionJob(String(res.jobId || ""), "沙箱构建与自举评测");
    } catch (err) {
      codeNotice.set("启动沙箱构建失败：" + String(err));
    }
  };

  const startCodeAgentReplay = async (proposalId: string, fixtureDir?: string) => {
    try {
      const res = await api("/evolution/code/agent-replay", {
        proposalId,
        fixtureDir: fixtureDir || undefined,
      });
      trackEvolutionJob(String(res.jobId || ""), "真实编程任务回放");
    } catch (err) {
      codeNotice.set("启动编程回放失败：" + String(err));
    }
  };

  const promoteCodeBundle = async (proposalId: string, overrideReason?: string, approvedBy?: string) => {
    try {
      const res = await api("/evolution/code/promote", {
        proposalId,
        approvedBy: approvedBy || LOCAL_APPROVER,
        overrideReason: overrideReason || undefined,
      });
      const notice = String(res.activationNotice || "已激活 bundle");
      codeNotice.set(notice);
      core.setNotice("Forge 自举 bundle 已激活（新 forge 子进程与新 Pi 会话立即生效）");
      await loadEvolution();
      await loadCodeBootstrap();
    } catch (err) {
      codeNotice.set("激活失败：" + String(err));
    }
  };

  const rollbackCodeBundle = async (proposalId?: string) => {
    try {
      const res = await api(
        proposalId ? "/evolution/code/rollback" : "/evolution/code/bundle/rollback",
        proposalId ? { proposalId, approvedBy: LOCAL_APPROVER } : { approvedBy: LOCAL_APPROVER },
      );
      codeNotice.set(String(res.activationNotice || "已回滚到上一个 Forge bundle"));
      core.setNotice("已回滚 Forge bundle 指针");
      await loadEvolution();
      await loadCodeBootstrap();
    } catch (err) {
      codeNotice.set("回滚失败：" + String(err));
    }
  };

  const proposeRuntimeConfig = async (input: {
    targetKind: string;
    config: Record<string, unknown>;
    hypothesis: string;
  }) => {
    try {
      const res = await api("/evolution/propose_config", {
        target_kind: input.targetKind,
        target_id: input.targetKind === "runtime_component" ? "runtime" : "global",
        hypothesis: input.hypothesis || "人工提出的运行时配置改进",
        config: input.config,
      });
      if (res.proposalId) evolutionSelectedId.set(String(res.proposalId));
      core.setNotice("已创建配置提案，可审阅 diff 后采纳生效");
      await loadEvolution();
    } catch (err) {
      core.setNotice("创建配置提案失败：" + String(err));
    }
  };

  const createLabCandidate = async () => {
    if (labBusy()) return;
    labBusy.set(true);
    try {
      const snapshots = await api("/fabric/snapshots", { project_id: projectId(), limit: 1 });
      const latest = (snapshots.snapshots || [])[0];
      if (!latest) {
        core.setNotice("还没有快照：先运行一次任务，再回实验室建候选");
        return;
      }
      const res = await api("/lab/candidate/create", { project_id: projectId(), snapshot_id: latest.id });
      core.setNotice("已从快照 " + String(latest.id).slice(0, 8) + " 创建候选，下一步在终端构建它");
      if (res.candidate) await loadLab();
    } catch (err) {
      core.setNotice("创建实验室候选失败: " + String(err));
    } finally {
      labBusy.set(false);
    }
  };

  const promoteBundle = async (bundleId: string) => {
    if (labBusy()) return;
    labBusy.set(true);
    try {
      await api("/lab/promote", { bundle_id: bundleId, approved_by: LOCAL_APPROVER });
      core.setNotice("已批准发布 " + bundleId.slice(0, 8));
      await loadLab();
    } catch (err) {
      core.setNotice("发布失败: " + String(err));
    } finally {
      labBusy.set(false);
    }
  };

  const rollbackBundle = async (target: string) => {
    if (labBusy()) return;
    labBusy.set(true);
    try {
      await api("/lab/rollback", { target, approved_by: LOCAL_APPROVER });
      core.setNotice("已回滚发布 " + target);
      await loadLab();
    } catch (err) {
      core.setNotice("回滚发布失败: " + String(err));
    } finally {
      labBusy.set(false);
    }
  };

  return {
    snapshots, layers, selectedLayerId, layerDiff, fabricBusy,
    graphQuery, graphResults, graphResultsTruncated, graphListBusy, graphContext, graphImpact, graphTab, graphDepth, graphBusy,
    opportunities, proposals, experiments, activeRevisions, promotions, evolutionBusy,
    effectiveness, experimentSamples, evolutionFilter, evolutionUseModel,
    evolutionInsights, evolutionInsightsBusy, evolutionInsightsApplied,
    evolutionOverrideTarget, evolutionOverrideReason, evolutionSampleDraft,
    evolutionSelectedId, selectEvolutionProposal,
    labCandidates, labBundles, labActive, labBusy,
    loadFabric, forkLayer, selectLayer, writeLayerFile, materializeLayer,
    loadGraphSymbols, searchGraphSymbols, setGraphQuery, selectGraphSymbol, runGraphImpact,
    setGraphTab, setGraphDepth, resetGraph,
    loadEvolution, scanOpportunities, autoEvolve, promoteProposal, rejectProposal, rollbackTarget,
    analyzeEvolutionInsights, applyEvolutionInsight, applyAllEvolutionInsights, clearEvolutionInsights,
    evolutionViewScope, setEvolutionViewScope, insightsScope, setInsightsScope,
    insightScopeModeOf, setInsightScope,
    beginOverride, cancelOverride, sendProposalToLab, setEvolutionFilter: (value: "all" | "pending" | "promoted" | "closed") => evolutionFilter.set(value),
    setEvolutionUseModel: (value: boolean) => evolutionUseModel.set(value),
    setEvolutionOverrideReason: (value: string) => evolutionOverrideReason.set(value),
    createEvolutionExperiment, beginEvolutionSample, updateEvolutionSampleDraft, cancelEvolutionSample,
    recordEvolutionSample, compareEvolutionExperiment,
    loadLab, createLabCandidate, promoteBundle, rollbackBundle,
    evolutionJobs, evolutionLevelFilter, codeActiveBundle, codeBundles, codeDesktopUiActive, defaultForgeRepo, defaultReplayFixtureDir, codeNotice,
    loadCodeBootstrap, trackEvolutionJob, startReplayExperiment, draftCodePatch, proposeCodePatch,
    startCodeBuildEval, startCodeAgentReplay, promoteCodeBundle, rollbackCodeBundle, proposeRuntimeConfig,
    setEvolutionLevelFilter: (value: string) => evolutionLevelFilter.set(value),
  };
}

export type EngineeringState = ReturnType<typeof createEngineering>;
