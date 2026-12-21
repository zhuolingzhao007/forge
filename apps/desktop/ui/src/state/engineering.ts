import { signal } from "nsh";
import { api } from "../api";
import type { StoreCore } from "./core";
import type {
  ActiveRevision,
  CodeSymbol,
  EvolutionExperiment,
  EvolutionOpportunity,
  EvolutionProposal,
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
  const evolutionBusy = signal(false);

  const labCandidates = signal<LabCandidate[]>([]);
  const labBundles = signal<RuntimeBundle[]>([]);
  const labActive = signal<ActiveRevision[]>([]);
  const labBusy = signal(false);

  const projectId = () => (core.project() ? core.project()!.id : undefined);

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
      const [opps, props, exps, active, promos] = await Promise.all([
        api("/evolution/opportunities", { limit: 100 }),
        api("/evolution/proposals", { limit: 100 }),
        api("/evolution/experiments", { limit: 100 }),
        api("/evolution/active", {}),
        api("/evolution/promotions", { limit: 100 }),
      ]);
      let loadedOpportunities = opps.opportunities || [];
      if (loadedOpportunities.length === 0) {
        // Backfill observations from completed historical runs and aggregate them
        // automatically the first time the Evolution Center opens.
        try {
          const scanned = await api("/evolution/scan", {});
          loadedOpportunities = scanned.opportunities || [];
        } catch {
          // keep the empty list; the explicit scan button surfaces errors
        }
      }
      opportunities.set(loadedOpportunities);
      proposals.set(props.proposals || []);
      experiments.set(exps.experiments || []);
      activeRevisions.set(active.active || []);
      promotions.set(promos.promotions || []);
    } catch (err) {
      core.setNotice("读取进化中心失败: " + String(err));
    }
  };

  const scanOpportunities = async () => {
    if (evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      const res = await api("/evolution/scan", {});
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
      const res = await api("/evolution/auto_evolve", {});
      const created = res.report?.created_proposals?.length ?? 0;
      core.setNotice(created > 0 ? "自动进化生成 " + String(created) + " 个待审批候选" : "自动进化：暂无可提炼的新经验");
      await loadEvolution();
    } catch (err) {
      core.setNotice("自动进化失败: " + String(err));
    } finally {
      evolutionBusy.set(false);
    }
  };

  const promoteProposal = async (proposalId: string) => {
    if (evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      await api("/evolution/promote", { proposal_id: proposalId, approved_by: LOCAL_APPROVER });
      core.setNotice("已提升 proposal " + proposalId.slice(0, 8));
      await loadEvolution();
    } catch (err) {
      core.setNotice("提升失败: " + String(err));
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

  const rollbackTarget = async (targetKind: string, targetId: string) => {
    if (evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      await api("/evolution/rollback", {
        target_kind: targetKind,
        target_id: targetId,
        approved_by: LOCAL_APPROVER,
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
    labCandidates, labBundles, labActive, labBusy,
    loadFabric, forkLayer, selectLayer, writeLayerFile, materializeLayer,
    loadGraphSymbols, searchGraphSymbols, setGraphQuery, selectGraphSymbol, runGraphImpact,
    setGraphTab, setGraphDepth, resetGraph,
    loadEvolution, scanOpportunities, autoEvolve, promoteProposal, rejectProposal, rollbackTarget,
    loadLab, createLabCandidate, promoteBundle, rollbackBundle,
  };
}

export type EngineeringState = ReturnType<typeof createEngineering>;
