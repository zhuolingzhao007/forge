# Forge Advanced Architecture — Completion Redesign

This document replaces the open-ended "deferred" list from
[`FORGE_ADVANCED.md`](FORGE_ADVANCED.md) with a concrete completion design. The
previous round proved the shared contracts (CAS/snapshots, CodeGraph, execution
manifest, observations, independent evaluation). This round adds the missing
Fabric workspace vertical slice and uses the real Sanguo project as a testbed;
the remaining Evolution / Lab / NSH work is re-sequenced into the slices below.

## Why redesign

The earlier plan listed ~20 independent features (Virtual workspace, Materializer,
Graph Overlay, semantic editing, Action Graph, Agent/Team/Skill/Knowledge
evolution, Forge Lab, NSH pages). Implemented separately, they would not create a
working loop: each layer needs the previous one's artifacts.

The redesign turns everything into **three vertical loops**, each with one
deterministic fixture and one real-project experiment (Sanguo):

```text
Loop A (done this round)  Snapshot -> Virtual layer -> Graph overlay -> Materialize
Loop B (next)             Observation -> Opportunity -> Candidate -> Experiment -> Promote/Rollback
Loop C (after B)          Stable Forge -> Candidate source layer -> Build -> Independent Harness -> Approve/Activate/Rollback
```

Principles:

1. **One source of truth**: reuse existing Agent/Team revision tables, observations,
   CAS/snapshots, `WorkspaceBackend`, `IndependentEvaluator` and `PromotionDecision`.
   Do not create parallel "Genome" storage unless it is a thin view over existing
   revision rows.
2. **Every feature has a deterministic acceptance test** and a Sanguo experiment;
   real model runs remain opt-in (credentials/budget are external).
3. **No destructive changes to Sanguo**: all experiments operate on immutable
   snapshots, virtual layers, temporary materialization directories and temp
   data dirs; the Sanguo working tree is only read.
4. **Explicit cuts**: LayerFS is an external dependency not present in this
   environment; only the Provider seam and benchmark plan are kept. OS-level
   untrusted-code sandboxing is a separate security milestone; Lab candidates
   are currently trusted local source changes with directory separation only.

## Status after this round (Loop A)

| Batch | Status | What exists | What remains |
|---|---|---|---|
| B03 Virtual workspace | **implemented core** | `workspace_layers` table (`0018`), `VirtualWorkspace::{fork,open,read_file,write_file,delete_file,apply_transaction,changes,diff_against_base,checkpoint_snapshot,discard}`, expected-content IDs, revision CAS, CLI `forge fabric layer ...`. | Directory-level entries/deletes, rename preview, multi-layer integration/merge into a target snapshot, layer GC/retention policy, NSH layer explorer. |
| B04 Materialization | **implemented core** | `Materializer::materialize_snapshot` (snapshot delta sync, sidecar manifest outside slot, symlinks/modes, integrity validation, preserves untracked build outputs), `MaterializationPool` LRU slot reuse, `forge fabric layer materialize --to DIR`. | Build-slot affinity/toolchain cost model, declared generated-source capture (`ProcessWritePolicy`), 2+ real compile slots, crash recovery of partial slot. |
| B05 workspace backends | **partial** | Shared / NativeClone / GitWorktree (earlier), VirtualWorkspace layer on CAS. | LayerFS/OverlayFS/reflink adapters (external LayerFS repo unavailable), benchmark matrix. |
| B06 Graph overlay | **implemented core** | `GraphFileSnapshot`, `GraphFragment` (symbols + public API fingerprint), `GraphOverlay` merges base + modified/deleted files, detects added/removed/signature-changed public API, lists invalidated consumers, queries via provider; CLI `forge fabric layer context <layer> <symbol>`. | Per-symbol freshness (current freshness is overlay-wide), in-memory provider (currently uses temp merged dir), true semantic cross-file invalidation beyond identifier references, persistent fragment cache. |
| B07 Semantic editing | **partial** | `replace_symbol_body_text` / `symbol_body_range` (brace languages: Rust/TS/JS/Swift/Go/Kotlin/Java/C; strings/comments/char-literal/lifetime aware), ToolGateway `replace_symbol_body` with hash guard/write scope/approval/edit journal, `forge fabric layer replace-symbol-body`; tests on Sanguo-compatible TS and Rust. | Signature edit, add import, rename symbol, Python indentation body, AST/parser validation (currently brace-balance check). |
| B08 Action graph / test impact | **deferred** | Reuses existing verification cache/check dedup, BuildFingerprint + BuildCoordinator library. | EngineeringAction graph, test-target mapping, changed-symbol→test impact analysis, action cache policies, evidence invalidation by snapshot. |
| C Evolution | **foundation** | Observations/detectors + independent sample comparison + promotion gate + manifest/agent revision refs. | All C01–C07 items below. |
| D Lab | **foundation** | Independent evaluator + fixtures + promotion policy; Loop A workspace/build primitives. | All D01–D07 items below. |
| NSH | **deferred** | Existing app still builds (`nsh check`). | Fabric/Evolution/Lab screens and Application API routes below. |

Migration total at Loop A was `0001`–`0018` (17 applied), 198 tests. After the
completion round below: migrations `0001`–`0020` (19 applied), `cargo test --workspace`:
**222 passed** (+ 11 `ui-native` tests), runtime 5 passed, `nsh check` clean, zero
compiler warnings (`cargo check --workspace --all-targets`), tool allowlist / runtime
schema 21/21.

## Completion round status (Loops B / C / D / E)

| Slice | Status | Delivered | Remaining |
|---|---|---|---|
| **B Evolution** (B1–B5) | **implemented** | Migration `0019`; `EvolutionService` + store + CLI `forge evolution ...`; opportunity aggregation; inactive Agent/Team candidates; Knowledge experience activation; Skill overlay in `<data_dir>/skills` with history + CLI skill loader merge; generic config target revision files (`active_config`) for Workflow/Tool/Provider/ContextPolicy/RuntimeComponent; experiments/samples via `compare_evaluations` + `PromotionDecision`; approval gate; `promote`/`rollback` for **all** target kinds; NSH 进化中心 with scan/promote/reject/rollback. | Generic config artifacts are consumed via `active_config` (components choose when to read); tool allowlist never auto-expands. Sanguo real-model benchmarks remain opt-in (foundation fixture real-model run passed). |
| **C Forge Lab** (C1–C4) | **implemented** | Migration `0020`; isolated fork/materialize/build slots; macOS Seatbelt sandbox by default (strict read/write roots, `--no-sandbox` opt-out); CAS build log + artifact metadata; versioned runtime bundles with Pi runtime host fallback copy; explicit-approval promote/rollback; `LabHarness` + all subject runtimes (sandboxed command subjects included); CLI + NSH 实验室 approval UI. Real self-build `cargo build -p forge-cli --offline` succeeded inside a sandboxed Lab slot; slot binary `doctor` passed with copied Pi runtime; candidate harness passed. | Sandbox targets macOS Seatbelt only; strict read roots may need `FORGE_SANDBOX_READ_ROOTS` for non-standard toolchains; no VM/container isolation. |
| **E Action Graph** (B08) | **implemented** | `forge-verification/src/action_graph.rs`: test-impact priority + unknown expansion; `plan_action_graph`; `execute_action_graph` (dependency order, failed-dep skip, persistent cache in `verification_cache` keyed `action:<fingerprint>`, input-change invalidation); `EvidenceStamp` invalidation; CLI `actions plan|impact|run`; Sanguo cache experiment (`cached=2/2` on repeat). | No compiler-derived dependency graph; resource leases stay in verification engine. |
| **D NSH workspaces** (§56–§61) | **implemented** | `ui-native/src/engineering/` routes for Fabric (snapshots/layers/fork/write/diff/materialize), Graph context, Evolution, Lab; sidebar 工程/进化/实验室; `FabricView` (layer create, diff, file staging, materialize), `GraphView`, `EvolutionView` (approve/reject/rollback), `LabView` (approval gate/rollback); `state/{fabric,graph,evolution,lab}.ts`; `nsh check` clean; `nsh run .` connected to dev server. | Visual screenshot verification blocked by macOS screen-recording/accessibility permissions on this host; no graph canvas or list virtualization. |

Sanguo real experiments for the completion round (details and exact commands in
`FORGE_ADVANCED.md`):

- **E (test impact)**: on the materialized Sanguo copy, `orders.tsx` mapped to
  explicit `orders-game` + codegraph `ui-and-ios` (`app/ios.test.tsx`,
  `app/ui.test.tsx`); `ext/sanguo-core/src/lib.rs` matched its manifest target;
  unknown path expanded to all 3 declared targets; `actions plan` emitted
  snapshot-keyed nodes.
- **B (evolution)**: `builtin:nsh-engineer` rev 2 candidate (review skill) with
  2 paired fixtures → Promote → active rev 2 → rollback rev 1; knowledge
  candidate (`scripts/nsh test <file>` constraint) promoted to active experience
  and rolled back to deprecated.
- **C (lab)**: candidate from snapshot `9f85772d…` staged `sanguo_lab_probe.ts`,
  materialized 441 files to an isolated slot, built (deterministic stub command),
  created `sanguo-nsh#1`/`#2` runtime bundles, promoted #1, promoted #2 to
  generation 2 and rolled back to #1 at generation 3; Sanguo source hashes
  unchanged. Lab harness ran the real `forge codegraph context` through a
  candidate subject on `symbol-exploration` → `task_success=true` (mock baseline
  execution_success=true, task_success=false).
- **D**: `nsh check` No type errors; `ui-native` 11 tests pass including
  engineering route shape test.

## Sanguo experiment (Loop A, actually executed)

All commands used `/tmp/forge-sanguo-adv/data`; Sanguo was **read-only** (hashes of
`app/src/screens/orders.tsx` and `app/src/game.ts` were identical before and after).

1. **Capture** (`forge fabric capture --workspace ~/Desktop/sanguo`):
   snapshot `9f85772d-db6c-4a4c-9e3f-1c3998310504`, source `git_baseline`,
   440 files, 411 dirty tracked paths + 25 untracked paths, no skipped files;
   `fabric verify`: `integrity=ok checked_objects=459 missing=0 corrupt=0`.
2. **Base graph context** (`forge fabric layer context <L> OrdersSheet`):
   `OrdersSheet` in `app/src/screens/orders.tsx:236`, consumers
   `app/src/screens/world.tsx` (plus self reference), tests `app/ios.test.tsx`,
   `app/ui.test.tsx`, freshness `current`.
3. **Virtual layer edits** (layer `94104afb-e91a-42b6-af66-5975cfb707ba`):
   - `replace-symbol-body` on `app/src/game.ts::startGame` (semantic body edit).
   - new file `app/src/sanguo_fabric_probe.ts` importing `startGame` and `OrdersSheet`.
   - changed `startGame` signature to add an optional `_options` parameter.
4. **Overlay results**:
   - `layer diff`: 2 modified/added files; real Sanguo files unchanged.
   - `layer context startGame`: merged source sees the new signature and the new
     probe consumer; `api_changes = [signature_changed startGame, added fabricProbe]`;
     invalidated consumers include `app/App.tsx:5` and `app/App.tsx:18`;
     freshness `partially_stale`; updated fragments for both changed files.
   - `layer context OrdersSheet`: consumers now include the new probe file.
5. **Checkpoint & materialize**:
   `checkpoint_snapshot` produced an immutable child snapshot (441 files, parent =
   base snapshot); `layer materialize --to /tmp/forge-sanguo-adv/materialized`
   wrote 441 files (~32.6 MB); materialized `game.ts` contains the semantic edit
   and signature change; probe file exists. Not run on the materialized copy:
   Sanguo tests (the snapshot intentionally excludes gitignored `node_modules`/
   `.ref`, so dependency installation/build would be needed first).

### Code-size refactor (this round)

Large Rust files were split along natural boundaries and inline test modules moved
to sibling `*_tests.rs` files (e.g. `apps/cli/src/main.rs` 4,075 → 175 lines with
`cli_support.rs`/`run_cmd.rs`/`team_run.rs`/`misc_cli.rs`; `forge-tools/src/lib.rs`
2,800 → 545 lines with `tools_read.rs`/`tools_write.rs`/`tools_run.rs`/
`tools_codegraph.rs`/`helpers.rs`; ui-native `team.rs`/`lib.rs` → `team/{plan,live,run}.rs`
and `ui_settings.rs`/`ui_live.rs`/`handlers.rs`; store/codegraph/artifact/application
modules split similarly). Dead code and unused dependencies were removed; the
workspace compiles with zero warnings. The largest production Rust file is now ~1,060
lines (`apps/cli/src/team_run.rs`) instead of 4,075.

## Slice B — Evolution Engine completion

Goal: turn the existing observation/investigation data into versioned candidates
with independent evaluation, promotion and rollback, without building a second
model or duplicating Agent/Team revisions.

### B1 Data model (migration `0019_evolution`)
- `improvement_opportunities` + `opportunity_observations` (spec §34), keyed by
  `observation kind + normalized fingerprint`, with occurrence counts, distinct
  runs, confidence, estimated benefit and status.
- `evolution_proposals` referencing an opportunity and target
  (`knowledge|skill|agent|team|tool|provider|workflow|context_policy`);
  `proposed_change_json`, baseline/candidate revisions, risk, status.
- `evolution_experiments` + `evolution_samples` storing the existing
  `EvaluationSample`/`EvaluationOutcome` (fixture, variant, repetition,
  environment/runtime fingerprint, outcome/metrics/evidence).
- `evolution_active_revisions` (CAS revision pointer per target/scope) and
  `promotions` (old/new revision, decision, approver, timestamps).

### B2 Opportunity registry
- Aggregate stored observations by `(kind, fingerprint)` across runs; update counts
  idempotently on each `collect_run`.
- Rank by `occurrence_rate × avoidable_cost × confidence − cost/risk`; expose
  `forge evolution opportunities [--json]`.

### B3 Candidate creation (reuse existing registries)
- **Agent**: `create_agent_candidate(agent_id, mutations)` clones the active
  `AgentRevision`, applies one mutation (enable/disable skill, model policy,
  context policy), stores revision `N+1` **inactive** via a new store method
  (`insert_agent_revision_only`); promotion calls `activate_revision`, rollback
  re-activates the baseline. No parallel AgentGenome table: the revision *is* the
  genome snapshot; the execution manifest pins the resolved genome.
- **Team**: same pattern with `TeamRevision` and a new inactive-revision insert;
  promotion/rollback updates the active revision pointer.
- **Knowledge**: proposal carries a candidate knowledge document + scope +
  evidence; promotion creates/activates the knowledge item through
  `KnowledgeService`; rollback deactivates via active pointer (existing
  `experiences` status machinery can mark deprecated).
- **Skill**: candidate instructions/manifest stored in CAS; promotion writes the
  skill directory only after approval; rollback keeps old revision pointer.
- Every candidate is created with status `Candidate`, never active.

### B4 Experiments and promotion
- Reuse `compare_evaluations` + `PromotionDecision` on persisted samples.
- `forge evolution experiment create|sample|compare`; experiment status
  `planned|running|evaluated|inconclusive`.
- Promotion requires `Promote`/`PromoteLimitedScope` + approval record (policy
  `requires_approval` default true); core updates never auto-promote.
- Rollback restores the previous active revision pointer; does not undo completed
  user file changes.
- Tests: opportunity aggregation from synthetic observations; agent candidate
  inactive revision + promotion/rollback; rejection on regression; insufficient
  samples; approval required; scoped active revision.

### B5 Sanguo evolution experiment (opt-in real model later)
- Seed observations from real Sanguo runs or deterministic fixture runs.
- Candidate 1: add a small review/verification skill to an NSH agent revision,
  evaluate on `benchmarks/fixtures/foundation/*` plus Sanguo headless fixtures
  (`ord.test.tsx`, `ui.test.tsx`) when model credentials are available.
- Candidate 2 (knowledge): record the verified `scripts/nsh test <file>` constraint
  (do not run full headless suite) as scoped knowledge; promotion limited to
  project scope after evidence passes.
- Record cold/warm cache and paired order; no automatic core updates.

## Slice C — Forge Lab completion (D01–D07)

Goal: let Forge build/evaluate a candidate Forge beside the stable binary without
overwriting itself.

1. **Self project registration**: register `thunder` as a project; capture a
   `ProjectSnapshot` of the current effective tree (including uncommitted files).
2. **Candidate source layer**: fork a `VirtualWorkspace` from that snapshot;
   development writes only into a layer; `checkpoint_snapshot` + `Materializer`
   produce a build slot under an isolated directory.
3. **Candidate build**: run `cargo check/test -p <affected>` and
   `cargo build -p forge-cli` in the slot through ProcessSupervisor with
   resource leases; store artifact ids/logs and a runtime bundle manifest
   (binary, Pi runtime dist, resources, schema/protocol versions).
4. **Independent harness** (`forge-benchmark-harness` or a `forge lab` module):
   - `SubjectRuntime` implementations: `InstalledForgeSubject` (current binary),
     `CandidateForgeSubject` (built candidate), `MockSubject` / `ReplaySubject`.
   - `Mock`/`Replay` suites cover Actor/RPC/tool/resource/recovery invariants
     without model calls; real-provider suites are opt-in.
   - Every subject gets an isolated data dir, copy of fixture workspace (from
     `prepare_fixture_workspace`), and independent evaluator from fixtures.
   - Metrics measured independently where possible (wall time, exit status,
     workspace diff, checks) and self-reported spans kept separate.
5. **First improvement**: `engineering.context` tool experiment — baseline binary
   vs candidate binary on symbol-exploration/large-json fixtures; promotion gate
   + approval; write runtime bundle and active version pointer; rollback record.
6. **Safety**: stable host keeps policy/evaluator/approval ownership; candidates
   never receive production credentials; activation requires explicit approval
   and DB migration dry-run on a copy; rollback is a version pointer switch.

Acceptance tests (deterministic, no long build by default): subject harness
contract with mock/command subjects; candidate layer snapshot/materialize test;
promotion/activation/rollback pointer tests; opt-in `#[ignore]` or documented
command for a real candidate build.

## Slice D — NSH workspaces (56–61)

Add routes and minimal read-only screens after Loop B/C APIs stabilize:
- Fabric: `/fabric/snapshots`, `/fabric/layers`, `/fabric/layer/diff`,
  `/fabric/materialize`; screens Layers + Diff.
- Graph: `/graph/context` (viewport query), Graph Viewer limited to 1–2 hop
  neighborhood with node budget.
- Evolution: `/evolution/opportunities`, `/evolution/proposals`,
  `/evolution/experiments`, `/evolution/active`; Evolution Center list/detail
  with approve/reject/rollback actions.
- Lab: `/lab/improvements`, `/lab/candidates`, `/lab/releases`; approval gate
  UI.
- Keep chat surface unchanged: new pages live under sidebar `Engineering`,
  `Evolution`, `Lab` sections. Every new route validates JSON at the
  `ui-native` boundary and calls `forge-application` services.

## Slice E — B08 Action Graph (parallel with B/C)

- Reuse `BuildFingerprint` + `BuildCoordinator` with `EngineeringAction` nodes
  (Compile/Generate/Check/Test) keyed by snapshot + environment + args.
- Test-impact mapping priority: explicit project mapping → compiler/build →
  codegraph references/imports → naming conventions; unknown mapping expands
  verification instead of skipping.
- Invalidate verification evidence when public API changes/snapshot changes.
- Sanguo fixture: `ext/sanguo-core` cargo unit test + `ord.test.tsx` only when
  changed files affect them.

## Explicit cuts / non-goals until external inputs exist

| Item | Cut |
|---|---|
| LayerFS/OverlayFS/reflink adapters | Keep `WorkspaceBackend` seam and benchmark definitions; no implementation until the actual LayerFS repo/version is provided and contract tests pass. |
| OS-level sandbox for untrusted Lab candidates | Current Lab separation is directory/process only; production untrusted execution needs OS sandbox and is a separate security milestone. |
| Real model experiments | Harness and fixtures are deterministic; real-provider runs require user-supplied model credentials and budget approval. |
| Remote host / mobile client | Existing authenticated HTTP host stays; transport hardening and mobile NSH are separate. |
| Automatic core updates | Never automatic; promotion requires approval and rollback plan. |

## Risks and controls

- **Sanguo data loss**: all experiments on snapshots/overlays/temp dirs; never run
  `git reset`/`clean` or write into Sanguo; materialization only to `/tmp`.
- **False confidence from syntax-level graph**: `QueryMetadata.incomplete_reasons`
  always states the local provider limitation; verification/acceptance never
  relies on CodeGraph certainty.
- **Promotion of regressions**: paired comparison rejects any new regression under
  default policy; insufficient samples produce `RequireMoreSamples`.
- **Disk growth**: CAS GC exists (`forge fabric gc`); add retention policy around
  experiment artifacts and materialization slots in Loop B/C.
- **Repository mutation during snapshot capture**: capture is a point-in-time
  manifest and verification can re-check referenced content; dirty/untracked state
  is preserved, and `verify_snapshot` catches missing objects.

## Execution order (state)

1. ~~**B1–B4** Evolution storage/service/CLI + tests (one migration `0019`)~~ — done.
2. ~~**C1–C4** Lab candidate subject/harness + CLI using Loop A primitives~~ — done core
   (real `forge-cli` candidate build remains opt-in).
3. ~~**E** Action Graph/test impact~~ — done core.
4. ~~**D** NSH routes/screens for Layers, Evolution Center, Lab; then smoke on
   Sanguo snapshots~~ — done core (read-mostly screens).
5. **Completed after initial report**: full `cargo build -p forge-cli` candidate
   build in a sandboxed Lab slot (real self-build experiment); Skill and generic
   config evolution targets; macOS Seatbelt sandbox hardening (macOS-only, default-on,
   strict read/write/network policy, `forge doctor` preflight); persistent Action Graph
   cache + `actions run`; NSH layer creation/file staging; real-model benchmark on the
   `symbol-exploration` fixture (passed, recorded in `FORGE_ADVANCED.md`). Remaining
   external: full Sanguo headless real-model benchmarks requiring the iOS/NSH test
   environment.
