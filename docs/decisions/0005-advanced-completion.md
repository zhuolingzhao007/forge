# ADR 0005: Advanced Architecture completion contracts (Evolution, Lab, Action Graph)

- **Status**: Accepted
- **Date**: 2026-12-20
- **Scope**: migrations `0019_evolution.sql` and `0020_lab.sql`, `EvolutionService`,
  `LabService`/`LabHarness`, `forge-verification::action_graph`, and the NSH
  `/fabric`, `/graph`, `/evolution`, `/lab` routes.

## Context

The foundation round established CAS snapshots, virtual workspace layers,
materialization, GraphOverlay, semantic editing, deterministic observations,
independent fixture evaluation and the promotion gate. The remaining Architecture
work needed to become usable without creating parallel object models or
auto-mutating the stable runtime.

## Decisions

1. **Agent/Team genome reuse existing revision tables.** Candidate Agent/Team
   revisions are stored inactive via `insert_agent_revision_only` /
   `insert_team_revision_only`; the active revision is unchanged until promotion.
   Rollback re-activates the recorded baseline revision. No parallel "Genome"
   table is introduced.
2. **Knowledge evolution activates experiences.** Knowledge proposals are stored
   as proposal JSON; promotion creates/activates an `Experience` through
   `KnowledgeService`; rollback marks it `deprecated`. Skill/Workflow/Tool/
   Provider/RuntimeComponent proposals can be recorded, but promotion returns an
   explicit "not implemented yet" error rather than pretending success.
3. **Promotion requires independent evidence + explicit approval.** Experiments
   persist `EvaluationSample` rows and compare via `compare_evaluations`; the
   `PromotionDecision` maps to proposal status. `Promote`/`PromoteLimitedScope`
   become eligible; `RequireHumanReview` becomes `awaiting_approval` and requires
   a non-empty `--approved-by`/`approved_by`. Rollback never undoes user files.
4. **Global scope default.** Active revision pointers use
   `scope_kind = "global"`, `scope_id = "*"` unless a caller supplies a scope;
   promotion records keep old/new revisions and approver.
5. **Lab candidates are isolated source layers + slots.** Candidate source edits
   live in `VirtualWorkspace` layers forked from a snapshot; materialization
   syncs checkpoint snapshots into `data_dir/lab/slots/<candidate-id>`.
   Runtime bundles store a manifest hash, binary metadata, Pi runtime dist
   presence, protocol metadata and source snapshot; activation is an explicit
   approval pointer switch and rollback restores the previous bundle revision.
6. **Lab subjects are evaluated independently.** `LabHarness` keeps evaluator
   files outside the workspace (rejecting workspace == fixture dir or workspace
   containing evaluator), measures wall time itself, separates self-reported
   metrics, and lets the fixture's evaluator decide `task_success`.
7. **Action Graph uses declared mapping + codegraph + heuristics.** Test impact
   priority is explicit project mapping → compiler/build manifest → codegraph
   references/imports → naming conventions; unknown mapping expands to all
   declared test targets instead of skipping tests. Action fingerprints include
   snapshot id, workspace inputs, environment and arguments; evidence stamps
   invalidate on snapshot, public API fingerprint or action-key changes.
8. **NSH boundary remains JSON + Rust-owned state.** New routes are handled by
   `ui-native/src/engineering.rs`, validate parameters, and call
   `forge-application`/`forge-store`/`forge-codegraph` services. Materialization
   from the UI is restricted to a safe directory under the Forge data dir.
9. **Safety limits are explicit.** Lab builds use `ProcessSupervisor` with a
   cleaned environment and timeout, but there is no OS sandbox; candidates are
   trusted local source changes separated by directories. Real model runs and
   full candidate `forge-cli` builds remain opt-in.

## Consequences

- Evolution and Lab share existing agent/team/knowledge/CAS/evaluation
  infrastructure and can be tested deterministically.
- Manual review is still needed for the new migrations, tool/protocol changes
  (none in this round beyond prior tools) and any future untrusted Lab runner.
- Skill-type evolution and a persistent Action Graph cache require a follow-up
  design before promotion of those targets is enabled.
