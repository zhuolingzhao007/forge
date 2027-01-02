import { signal } from "nsh";
import { t } from "../i18n";
import { api } from "../api";
import type { CodePatchFile } from "../api/evolution";
import { DEFAULT_OVERRIDE_REASON, LOCAL_APPROVER, parseCodePatch, summarizeSkipReasons } from "../lib/evolutionPlan";
import {
  defaultScopeModeOf,
  findingScopeMode,
  isProjectBindableKind,
  type EvolutionViewScope,
  type ScopeMode,
} from "../lib/evolutionScope";
import type { ProjectContext } from "./core";
import type { PublicState } from "./publicState";
import type {
  ActiveRevision,
  EvolutionEffectivenessRow,
  EvolutionExperiment,
  EvolutionJobState,
  EvolutionInsightsResult,
  EvolutionOpportunity,
  EvolutionProposal,
  EvolutionSampleRecord,
  PromotionRecord,
  RuntimeBundle,
} from "../types";

export function createEvolution(core: ProjectContext) {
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

  const projectId = () => core.project()?.id;
  const effectiveViewScope = (): EvolutionViewScope =>
    evolutionViewScope() === "project" && projectId() ? "project" : "all";
  const viewScopeQuery = () => ({
    project_id: projectId(),
    view_scope: effectiveViewScope(),
  });

  let loadSeq = 0;
  const loadEvolution = async () => {
    const seq = ++loadSeq;
    const scope = viewScopeQuery();
    const isCurrent = () => seq === loadSeq && scope.project_id === projectId() && scope.view_scope === effectiveViewScope();
    try {
      const [opps, props, exps, active, promos, eff] = await Promise.all([
        api("/evolution/opportunities", { limit: 100, ...scope }),
        api("/evolution/proposals", { limit: 100, ...scope }),
        api("/evolution/experiments", { limit: 100 }),
        api("/evolution/active", scope),
        api("/evolution/promotions", { limit: 100, ...scope }),
        api("/evolution/effectiveness", { limit: 100, ...scope }),
      ]);
      if (!isCurrent()) return;
      let loadedOpportunities = opps.opportunities || [];
      if (loadedOpportunities.length === 0) {
        // Backfill observations from completed historical runs and aggregate them
        // automatically the first time the Evolution Center opens.
        try {
          const scannedRes = await api("/evolution/scan", scope);
          loadedOpportunities = scannedRes.opportunities || [];
        } catch {
          // keep the empty list; the explicit scan button surfaces errors
        }
      }
      if (!isCurrent()) return;
      const loadedExperiments: EvolutionExperiment[] = exps.experiments || [];
      const sampled = loadedExperiments.slice(0, 40);
      const sampleMap: Record<string, EvolutionSampleRecord[]> = {};
      const sampleResults = await Promise.all(
        sampled.map((exp) =>
          api("/evolution/experiment/samples", { experiment_id: exp.id }).catch(() => ({ samples: [] })),
        ),
      );
      if (!isCurrent()) return;
      sampled.forEach((exp, index) => {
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
      await loadCodeBootstrap();
    } catch (err) {
      if (isCurrent()) core.setNotice(t("error.evolutionLoadFailed") + String(err));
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
      core.setNotice(t("evolution.scannedOpportunitiesNotice", { n: (res.opportunities || []).length }));
      // Scanning rewrites opportunities, so proposals/experiments read after it
      // must come from the same pass instead of a stale list.
      await loadEvolution();
    } catch (err) {
      core.setNotice(t("error.scanFailed") + String(err));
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
      const fallback = res.model_error ? t("lab.modelFallbackRules") : "";
      const skipNote = summarizeSkipReasons(res.report);
      core.setNotice(
        created > 0
          ? t("evolution.generatedProposalsSummary", { n: created, mode: byModel ? t("common.modelDraftedTag") : fallback || t("evolution.ruleBased"), skip: skipNote })
          : t("evolution.noNewProposals", { mode: fallback, skip: skipNote || t("evolution.skipReasonHint") }),
      );
      await loadEvolution();
    } catch (err) {
      core.setNotice(t("error.autoEvolutionFailed") + String(err));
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
          ? t("evolution.aiSuggestionsSummary", { scope: scope === "project" ? t("project.currentProject") : t("project.allProjects"), n: (res.findings || []).length })
          : t("graph.aiNoSuggestions"),
      );
    } catch (err) {
      core.setNotice(t("error.aiAnalysisFailed") + String(err));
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
      const res = await api("/evolution/insights/apply", {
        findings: [{ ...finding, scope: insightScopeModeOf(index) }],
        projectId: projectId(),
      });
      const created = res.created || [];
      const skipped = res.skipped || [];
      if (created.length > 0) {
        const first = created[0];
        evolutionInsightsApplied.update((m) => ({ ...m, [index]: first.id }));
        core.setNotice(t("evolution.draftProposalPrefix") + (first.title || finding.title));
        selectEvolutionProposal(first.id);
        await loadEvolution();
      } else {
        core.setNotice(t("evolution.noProposalPrefix") + (skipped[0] ? skipped[0].reason : t("common.unknownReason")));
      }
    } catch (err) {
      core.setNotice(t("error.proposalGenerateFailed") + String(err));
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
      const res = await api("/evolution/insights/apply", {
        findings: pending.map((row) => ({ ...row.finding, scope: insightScopeModeOf(row.index) })),
        projectId: projectId(),
      });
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
      const skipNote = skipped.length > 0 ? t("skills.skippedItemsNote", { n: skipped.length, reason: skipped[0].reason }) : "";
      core.setNotice(t("evolution.draftProposalsGenerated", { n: created.length, skip: skipNote }));
      if (created.length > 0) selectEvolutionProposal(created[0].id);
      await loadEvolution();
    } catch (err) {
      core.setNotice(t("error.proposalGenerateFailed") + String(err));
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
      const targetProposal = proposals().find((p) => p.id === proposalId);
      const resolvedMode =
        scopeMode ||
        (targetProposal && isProjectBindableKind(targetProposal.target_kind)
          ? defaultScopeModeOf(targetProposal)
          : "global");
      const res = await api("/evolution/promote", {
        proposal_id: proposalId,
        approved_by: LOCAL_APPROVER,
        project_id: projectId(),
        scope_mode: resolvedMode,
        ...(force ? { force: true, override_reason: reason || evolutionOverrideReason() } : {}),
      });
      const record = res.promotion;
      const scopeText = res.active?.scope_kind === "project" ? t("mission.projectScopeTag") : t("evolution.globalScope");
      core.setNotice(
        t("evolution.promotionApplied", { kind: String(record.target_kind || "proposal"), id: proposalId.slice(0, 8) }) +
          (force ? t("evolution.manualApprovedNote") : t("evolution.appliesNextRun")) +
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
        core.setNotice(t("evolution.noExperimentEvidenceHint"));
      } else {
        core.setNotice(t("error.promotionFailed") + message);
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
      core.setNotice(t("lab.selectProjectFirstHint"));
      return;
    }
    evolutionBusy.set(true);
    try {
      const res = await api("/evolution/send_to_lab", {
        proposal_id: proposalId,
        workspace: project.root,
      });
      const candidateId = String(res.candidate?.id || "");
      core.setNotice(t("lab.candidateCreatedMessage", { id: candidateId.slice(0, 8) }));
      await loadEvolution();
    } catch (err) {
      core.setNotice(t("error.sendToLabFailed") + String(err));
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
      core.setNotice(t("evolution.experimentCreated") + String(experimentId || "").slice(0, 8));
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
      core.setNotice(t("error.createExperimentFailed") + String(err));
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
      core.setNotice(t("lab.sampleRecorded", { variant: draft.variant }));
      evolutionSampleDraft.set(null);
      await loadEvolution();
    } catch (err) {
      core.setNotice(t("error.recordSampleFailed") + String(err));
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
      core.setNotice(t("lab.experimentResult") + String(decision));
      await loadEvolution();
    } catch (err) {
      core.setNotice(t("error.comparisonFailed") + String(err));
    } finally {
      evolutionBusy.set(false);
    }
  };

  const rejectProposal = async (proposalId: string) => {
    if (evolutionBusy()) return;
    evolutionBusy.set(true);
    try {
      await api("/evolution/reject", { proposal_id: proposalId });
      core.setNotice(t("evolution.proposalRejectedNotice") + proposalId.slice(0, 8));
      await loadEvolution();
    } catch (err) {
      core.setNotice(t("error.rejectFailed") + String(err));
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
      core.setNotice(t("git.rolledBack") + targetKind + ":" + targetId);
      await loadEvolution();
    } catch (err) {
      core.setNotice(t("error.rollbackFailedTitle") + String(err));
    } finally {
      evolutionBusy.set(false);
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
        api("/evolution/code/active"),
        api("/evolution/fixtures/default").catch(() => ({ defaultFixtureDir: "" })),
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
          const createdPid = job.result && typeof job.result === "object" ? (job.result as Record<string, unknown>).proposalId : undefined;
          if (job.status === "completed" && typeof createdPid === "string" && createdPid) {
            evolutionLevelFilter.set("all");
            evolutionSelectedId.set(createdPid);
          }
          if (job.status === "completed") {
            core.setNotice(label + t("status.completedSuffix"));
          } else {
            core.setNotice(label + t("error.failedPrefixLabel") + String(job.error || "").slice(0, 200));
          }
        }
      } catch {
        clearInterval(jobTimers.get(jobId));
        jobTimers.delete(jobId);
      }
    };
    void poll();
    const timer = setInterval(() => void poll(), 1500);
    jobTimers.set(jobId, timer);
  };

  const startReplayExperiment = async (proposalId: string, fixtureDir?: string, repetitions?: number) => {
    try {
      const res = await api("/evolution/experiment/replay", {
        proposal_id: proposalId,
        fixtureDir: fixtureDir && fixtureDir.trim() ? fixtureDir.trim() : undefined,
        repetitions: repetitions || 1,
      });
      core.setNotice(t("evolution.replayExperimentStarted"));
      trackEvolutionJob(String(res.jobId || ""), t("evolution.replayExperimentTitle"));
    } catch (err) {
      core.setNotice(t("error.replayStartFailed") + String(err));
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
      codeNotice.set(t("mission.codePatchStartedHint"));
      trackEvolutionJob(String(res.jobId || ""), t("action.generatePatch"));
    } catch (err) {
      codeNotice.set(t("error.patchDraftStartFailed") + String(err));
    }
  };

  const proposeCodePatch = async (input: {
    summary?: string;
    hypothesis?: string;
    forgeRepo?: string;
    codePatchText?: string;
    files?: CodePatchFile[];
  }) => {
    try {
      const patch = parseCodePatch(input);
      const res = await api("/evolution/code/propose", {
        ...patch,
        hypothesis: input.hypothesis || patch.summary,
        forgeRepo: input.forgeRepo || undefined,
      });
      const pid = String(res.proposalId || "");
      if (pid) evolutionSelectedId.set(pid);
      codeNotice.set(t("lab.patchProposalCreated"));
      await loadEvolution();
      return pid;
    } catch (err) {
      codeNotice.set(t("git.patchProposalFailed") + String(err));
      return null;
    }
  };

  const startCodeBuildEval = async (proposalId: string, forgeRepo?: string) => {
    try {
      const res = await api("/evolution/code/build-eval", {
        proposalId,
        forgeRepo: forgeRepo || undefined,
      });
      trackEvolutionJob(String(res.jobId || ""), t("lab.sandboxBootstrapTitle"));
    } catch (err) {
      codeNotice.set(t("error.sandboxBuildStartFailed") + String(err));
    }
  };

  const startCodeAgentReplay = async (proposalId: string, fixtureDir?: string) => {
    try {
      const res = await api("/evolution/code/agent-replay", {
        proposalId,
        fixtureDir: fixtureDir || undefined,
      });
      trackEvolutionJob(String(res.jobId || ""), t("lab.taskReplay"));
    } catch (err) {
      codeNotice.set(t("error.codingReplayFailed") + String(err));
    }
  };

  const promoteCodeBundle = async (proposalId: string, overrideReason?: string, approvedBy?: string) => {
    try {
      const res = await api("/evolution/code/promote", {
        proposalId,
        approvedBy: approvedBy || LOCAL_APPROVER,
        overrideReason: overrideReason || undefined,
      });
      const notice = String(res.activationNotice || t("evolution.bundleActivated"));
      codeNotice.set(notice);
      core.setNotice(t("evolution.runtimeBundleActivated"));
      await loadEvolution();
    } catch (err) {
      codeNotice.set(t("error.activationFailed") + String(err));
    }
  };

  const rollbackCodeBundle = async (proposalId?: string) => {
    try {
      const res = proposalId
        ? await api("/evolution/code/rollback", { proposalId, approvedBy: LOCAL_APPROVER })
        : await api("/evolution/code/bundle/rollback", { approvedBy: LOCAL_APPROVER });
      codeNotice.set(String(res.activationNotice || t("evolution.rolledBackBundle")));
      core.setNotice(t("lab.bundleRolledBack"));
      await loadEvolution();
    } catch (err) {
      codeNotice.set(t("error.rollbackFailedLabel") + String(err));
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
        hypothesis: input.hypothesis || t("evolution.manualConfigImprovement"),
        config: input.config,
      });
      if (res.proposalId) evolutionSelectedId.set(String(res.proposalId));
      core.setNotice(t("evolution.configProposalCreated"));
      await loadEvolution();
    } catch (err) {
      core.setNotice(t("error.configProposalCreateFailed") + String(err));
    }
  };

  const setCodeNotice = (message: string) => {
    codeNotice.set(message);
  };

  return {
    opportunities, proposals, experiments, activeRevisions, promotions, evolutionBusy,
    effectiveness, experimentSamples, evolutionFilter, evolutionUseModel,
    evolutionInsights, evolutionInsightsBusy, evolutionInsightsApplied,
    evolutionOverrideTarget, evolutionOverrideReason, evolutionSampleDraft,
    evolutionSelectedId, selectEvolutionProposal,
    loadEvolution, scanOpportunities, autoEvolve, promoteProposal, rejectProposal, rollbackTarget,
    analyzeEvolutionInsights, applyEvolutionInsight, applyAllEvolutionInsights, clearEvolutionInsights,
    evolutionViewScope, setEvolutionViewScope, insightsScope, setInsightsScope,
    insightScopeModeOf, setInsightScope,
    beginOverride, cancelOverride, sendProposalToLab, setEvolutionFilter: (value: "all" | "pending" | "promoted" | "closed") => evolutionFilter.set(value),
    setEvolutionUseModel: (value: boolean) => evolutionUseModel.set(value),
    setEvolutionOverrideReason: (value: string) => evolutionOverrideReason.set(value),
    createEvolutionExperiment, beginEvolutionSample, updateEvolutionSampleDraft, cancelEvolutionSample,
    recordEvolutionSample, compareEvolutionExperiment,
    evolutionJobs, evolutionLevelFilter, codeActiveBundle, codeBundles, codeDesktopUiActive, defaultForgeRepo, defaultReplayFixtureDir, codeNotice,
    loadCodeBootstrap, trackEvolutionJob, startReplayExperiment, draftCodePatch, proposeCodePatch,
    startCodeBuildEval, startCodeAgentReplay, promoteCodeBundle, rollbackCodeBundle, proposeRuntimeConfig,
    setCodeNotice,
    setEvolutionLevelFilter: (value: string) => evolutionLevelFilter.set(value),
  };
}

export type EvolutionState = PublicState<ReturnType<typeof createEvolution>>;
