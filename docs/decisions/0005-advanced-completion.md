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
2. **All target kinds promote and roll back.** Knowledge proposals activate an
   `Experience` through `KnowledgeService` and rollback marks it `deprecated`;
   Skill proposals write `SKILL.md`/`manifest.toml` into revision history under
   `evolution/skill_history/<id>/r<N>` and the active overlay `<data_dir>/skills/<id>/`
   (CLI skill loading merges the overlay over builtin resources; rollback restores the
   previous revision or removes the overlay back to builtin). Workflow/Tool/Provider/
   ContextPolicy/RuntimeComponent proposals write immutable config revision files
   under `evolution/configs/<kind>/<id>/r<N>.json` and expose `active_config`; tool
   allowlists and credentials are never auto-mutated (ADR-020).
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
9. **OS sandbox is available and opt-in.** `forge-environment::sandbox` wraps
   commands with macOS Seatbelt (`sandbox-exec`) or Linux bubblewrap (`bwrap`),
   denying network unless requested and limiting writes to explicit roots. Lab
   build (`--sandbox`) and Lab harness command subjects support it; the real
   `cargo build -p forge-cli --offline` self-build and candidate harness were
   executed under the macOS sandbox. The Linux path is implemented but untested
   on this host.
10. **Action Graph executes and caches.** `execute_action_graph` runs nodes in
    dependency order, skips dependents of failed nodes, and stores outcomes in the
    existing `verification_cache` table under `action:<fingerprint>` so identical
    snapshots/environment/args reuse results and input changes rerun only affected
    nodes.
11. **Lab bundles self-contain Pi runtime dist.** When a candidate snapshot omits
    gitignored `runtime/pi/dist`, bundle creation copies the host dist into the
    candidate slot (recorded as `host-fallback`) so the promoted bundle's binary
    passes `doctor`. Promoted candidates may create further runtime bundles.
12. **Knowledge/Agent/Team/Skill/config rollback follows the active pointer.**
    Rollback toggles current↔previous active revisions; Knowledge rollback deprecates
    instead of hard-deleting rows.

## Consequences

- Evolution and Lab share existing agent/team/knowledge/CAS/evaluation
  infrastructure and can be tested deterministically.
- Manual review is still needed for the new migrations, tool/protocol changes
  (none in this round beyond prior tools) and any future untrusted Lab runner.
- Skill-type evolution and a persistent Action Graph cache require a follow-up
  design before promotion of those targets is enabled.
