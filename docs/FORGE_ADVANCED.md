# Forge Advanced Architecture — Implementation Record (Round 1)

This file records execution of the "Forge Advanced Architecture" specification
(Forge Fabric / Forge Evolution / Forge Lab). It follows the document's own
implementation order: §68's first-round task ("Forge Fabric / Evolution Foundation")
plus supporting pieces. Later phases are listed with explicit status; the revised
completion plan is in [`ADVANCED_COMPLETION_PLAN.md`](ADVANCED_COMPLETION_PLAN.md).

The previous rounds remain documented in [`FORGE_2_0.md`](FORGE_2_0.md) and
[`EXECUTION_ENGINE.md`](EXECUTION_ENGINE.md).

## Scope executed in this round (§68 first round)

1. Repository mapping — see "Source map" below.
2. Shared contracts frozen in `forge-domain` + existing module boundaries.
3. **A03 Storage Foundation** — immutable content-addressed objects, tree objects,
   project snapshots, incremental capture, snapshot diff, CAS references, staged
   writes with recovery, dirty workspace preservation, mark-and-sweep GC.
4. **B01/B02 Graph Foundation** — `EngineeringGraphService`, stable symbol keys,
   query metadata (freshness/providers/limitations), multi-symbol context with
   shared token budget, and a high-level `engineering_context` tool.
5. **A01 Execution Manifest** — frozen per-run manifest persisted for `forge run`
   and `forge team`.
6. **A02 Observation Foundation** — deterministic detectors over existing
   observability traces; idempotent observation persistence.
7. **Step 3D Independent Evaluation Foundation** — isolated fixture source vs
   evaluator, separate execution success and acceptance, paired comparison,
   promotion gate, six deterministic fixtures.
8. **Step 4 Vertical Integration** — automated test covering: open project →
   capture snapshot → engineering.context → frozen manifest → authorized edit via
   ToolGateway → new snapshot + ChangeSet → targeted verification → observations →
   independent evaluation comparison.
9. Step 5 compatibility — existing CLI/Pi loop/policy/verification behavior kept;
   no new external dependencies; all workspace tests pass.

## Shared contracts (Step 2)

| Contract | Location | Notes |
|---|---|---|
| `ContentId` | `crates/forge-domain/src/fabric.rs` | 32-byte BLAKE3, serialized/DB as lowercase hex (shared with existing `artifacts.content_id`). |
| `TreeObject` / `TreeEntry` | `crates/forge-domain/src/fabric.rs` | Deterministic binary encoding (`FORGETREE\x01`, length-prefixed, sorted entries) in `forge-artifacts::cas`. File/Directory/Symlink entries. UTF-8 names only for now; non-UTF-8 paths are skipped and counted in snapshot metadata. |
| `ProjectSnapshot`, `GitBaseline`, `SnapshotSource`, `SnapshotCaptureMode` | `crates/forge-domain/src/fabric.rs` | Immutable snapshot row in `fabric_snapshots`; captures dirty tracked + untracked files read from the effective working tree. |
| `SnapshotChange`, `SnapshotDiff` | `crates/forge-domain/src/fabric.rs` | Created / Modified / Deleted with before/after content ids, sizes, modes; deterministic fingerprint. |
| `ArtifactStore` / `ObjectStore` | `crates/forge-artifacts/src/lib.rs`, `src/cas.rs` | One physical namespace `objects/b3/<2>/<62>` + shared `cas_objects` index; `artifacts` remains domain metadata for user-facing attachments. Staging in `objects/staging`. |
| `WorkspaceBackend` | `crates/forge-workspace/src/backends.rs` | Shared / NativeClone / GitWorktree (from Forge 2.0 round). |
| `WorkspaceLayer`, `OverlayEntry`, `LayerOperation` | `crates/forge-domain/src/fabric.rs`; `crates/forge-workspace/src/virtual_ws.rs` | Logical copy-on-write layer persisted in `workspace_layers`; expected-content checks, revision CAS, atomic multi-file transaction, checkpoint snapshot, discard. |
| `GraphFileSnapshot`, `GraphFragment`, `GraphOverlay` | `crates/forge-codegraph/src/overlay.rs` | Base/merged file views, public API fingerprints, added/removed/signature-changed detection, invalidated consumers, freshness/limitations. |
| `replace_symbol_body` (semantic edit) | `crates/forge-codegraph/src/edit.rs`; `forge-tools` | Brace-language symbol body replacement with hash guard/approval/edit journal; layer CLI variant. |
| `CodeGraphProvider` / `EngineeringGraphService` | `crates/forge-codegraph/src/lib.rs` | Existing provider trait extended with default `symbols_in_file`; high-level query/explore service over the provider. |
| `EngineeringQuery` / `EngineeringQueryResult` | `crates/forge-codegraph/src/lib.rs` | FindSymbol, Definition, References, Impact, RelatedTests, Context. |
| `AgentRevisionRef`, `ModelIdentity`, `SkillRevisionRef`, `KnowledgeRevisionRef`, `ToolRevisionRef`, `ProviderRevision`, `ExecutionManifest` | `crates/forge-domain/src/execution.rs` | Manifest sealed with `fingerprint = BLAKE3(canonical manifest without fingerprint)`. Optional fields mean unavailable; `unavailable: Vec<String>` records why. |
| `Observation`, `ObservationKind`, `ObservationDraft`, `ObservationSeverity` | `crates/forge-domain/src/observations.rs` | Deterministic detectors; `fingerprint = BLAKE3(kind|normalized_subject_key)` for cross-run aggregation; unique `(run_id, fingerprint)` for idempotency. |
| `IndependentFixture`, `EvaluationRequest`, `EvaluationOutcome`, `IndependentEvaluator`, `CommandIndependentEvaluator` | `crates/forge-evaluation/src/independent.rs` | Evaluator commands and scripts live outside `source/`; only `source/` is copied to the candidate workspace. |
| `EvaluationSample`, `EvaluationComparison`, `PromotionPolicy`, `PromotionDecision` | `crates/forge-evaluation/src/independent.rs` | Paired comparison by `(fixture_id, repetition)`; quality regressions and primary-metric improvement feed the conservative gate. |

Design decision: new CAS tables store content ids as TEXT hex (not BLOB) so there is
one identity representation shared with the existing artifacts table and object paths.
See `docs/decisions/0004-advanced-foundation-contracts.md`.

## Database migrations `0017`–`0020`

- `0017_fabric_foundation`: `cas_objects` — content id PK (hex), kind (`blob`/`tree`), size, storage kind, timestamps; `cas_references` — owner → content id; `fabric_snapshots` — snapshot id, project id, root tree, parent, source kind, git baseline JSON, metadata JSON; `execution_manifests` — run id PK, manifest JSON, fingerprint; `observations` — run/task/attempt/agent instance, kind, fingerprint, subject/context/metrics/evidence JSON, severity; unique `(run_id, fingerprint)`.
- `0018_virtual_workspace`: `workspace_layers` — layer id, project, base snapshot (FK), optional checkpoint root tree, overlay JSON, owner, status (`active`/`discarded`), revision, timestamps.
- `0019_evolution`: `improvement_opportunities` (key, category, observation kind/fingerprint, occurrence/distinct runs, confidence, benefit JSON, status) + `opportunity_observations`; `evolution_proposals` (opportunity FK, target kind/id, baseline/candidate revision, hypothesis, proposed change JSON, risk, status); `evolution_experiments` (proposal FK, specification, baseline/evaluator fingerprints, status, timestamps); `evolution_samples` (unique experiment/fixture/variant/repetition, execution/checks/task success, duration, metrics, environment/runtime fingerprints); `evolution_active_revisions` (target/scope pointer with previous revision + generation); `promotions` (old/new revision, decision, approver, rolled_back_at).
- `0020_lab`: `lab_candidates` (base snapshot FK, source layer, isolated slot path, status, manifest JSON, build log blob) and `runtime_bundles` (candidate FK, target id, monotonic revision, label/version, manifest JSON + hash, status, unique `(target_id, revision)`).

Existing migrations `0001`–`0016` are unchanged. Migration count is now 19.

## Phase / batch status

Legend: implemented / partial / deferred.

| Batch | Status | Delivered | Deferred / limitations |
|---|---|---|---|
| A01 Execution Manifest | **implemented** | `ExecutionManifest` contract, `ExecutionManifestService`, persisted for `forge run` and `forge team`; `forge manifest show/list`; records agent revision(s), resolved model, skill versions, knowledge ids, tool list, providers, project snapshot, policy fingerprint, Pi SDK version, Forge version, environment. | Knowledge revisions are not versioned yet (ids recorded with revision 0 + `unavailable` note); context manifest artifact not persisted (explicit `unavailable`); team manifest records the run's default model while per-task model choices remain in spans. |
| A02 Trace & Observation | **partial** | `ObservationKind` dataset, `ObservationDetector` trait, six deterministic detectors reusing `forge-observability` (`RepeatedFileRead`, `RepeatedCommand`, `RepeatedDiagnostic`, `ResourceWait`, `ContextWaste` → excessive context/requests/duplicate implementation, `ExcessiveModelRequests`), fingerprint normalization, idempotent persistence, auto-collect after `forge run`/`forge team`, CLI `forge observations collect|analyze|list`. | No Opportunity Registry yet; no Knowledge/Skill/Agent/Team candidates; detectors do not yet cover every waste finding (`repeated_edit_patch`, `verification_rerun`); no model-cost observation; no cross-run aggregation queries. |
| A03 CAS & Snapshot | **implemented** | `ObjectStore` (blobs, deterministic tree objects, snapshots, persistent tree update/remove, flatten, snapshot read, diff, integrity verify, references, staging cleanup, mark-and-sweep GC with creation grace), git-aware capture preserving dirty tracked + untracked files, incremental capture with content/tree dedup, CLI `forge fabric capture|snapshots|show|diff|read|verify|staging-clean|gc`; snapshot capture wired into `forge run`/`forge team`; `run.change_set` durable event. | Capture scans every working-tree file (no mtime cache or file watcher yet); non-UTF-8 paths skipped (reported); files > 50 MB skipped (reported in metadata); no snapshot deletion/restore-to-working-tree UI; GC does not manage legacy artifact objects that never got a cas_objects row (they are still kept as roots via `artifacts`). |
| B01 CodeGraph Gateway | **partial** | Generic provider boundary (local provider + injectable via `ToolGateway::with_codegraph`), stable symbol key (`path::kind::name`), `symbols_in_file`, `EngineeringGraphService` query/explore, `QueryMetadata` with freshness/providers/limitations, `engineering_context` tool + alias `engineering.context`/`engineering.explore`, CLI `forge codegraph ...`. | Syntax-level local provider only; no tree-sitter/LSP/SCIP/external MCP adapter; symbol keys do not survive file renames; no incremental indexing/watcher; `include` sections are informational only; freshness is always `current` for indexed results with explicit limitation text. |
| B02 Context Pack | **partial** | Existing layered `ContextPack` + stable prompt prefix; high-level graph context with shared token budget across multiple symbols; a compact `engineering_context` payload suited for prompt assembly. | Graph results are not yet auto-merged into the CLI team ContextPack; no persisted ContextManifest artifact per invocation; no graph-based context selection ranking. |
| B03 Virtual workspace | **implemented core** | `workspace_layers` (`0018`), `VirtualWorkspace` fork/open/read/write/delete/atomic transaction with revision CAS, expected-content checks, `changes`/`diff_against_base`/`checkpoint_snapshot`/`discard`, CLI `forge fabric layer ...`; Sanguo dirty snapshot experiment; NSH 工作区 page lists snapshots/layers/diffs, creates a layer from the latest snapshot (`/fabric/layer/fork`), writes files into a layer (`/fabric/layer/write`) and materializes into the data dir. | Directory entries/deletes, layer merge/retention/GC policy, visual diff editor. |
| B04 Materialization | **implemented core** | `Materializer` incremental snapshot sync into a slot (sidecar manifest outside slot, file/symlink/mode handling, removed-file cleanup, integrity validation, untracked build outputs preserved), `MaterializationPool` LRU reuse, CLI `fabric layer materialize`, Lab candidate slots use the same overlap-safe sync. | Declared generated-source capture (`ProcessWritePolicy`), slot affinity/toolchain cost model, crash recovery, parallel compile slots benchmark. |
| B05 Native Clone & LayerFS | **partial (previous round)** | Shared / NativeClone (APFS CoW + copy fallback) / GitWorktree backends with manifest snapshots and contract tests; CAS virtual layer backend. | LayerFS/OverlayFS/reflink backends and backend benchmark matrix deferred (external LayerFS unavailable). |
| B06 Graph Overlay | **implemented core** | `GraphFileSnapshot`/`GraphFragment`/`GraphOverlay`: merged source queries, public API fingerprint, added/removed/signature-changed detection, invalidated consumers, freshness/limitations, CLI `fabric layer context`, NSH 代码图 page for symbol context queries; Sanguo signature-change experiment. | Per-symbol freshness (currently overlay-wide), in-memory provider (temp merged dir used), persistent fragment cache, semantic (non-identifier) dependency invalidation. |
| B07 Semantic Editing | **partial** | `replace_symbol_body` ToolGateway tool (hash guard, write scope, approval, edit journal, diff) + `forge fabric layer replace-symbol-body`; brace languages, strings/comments/lifetimes handling; tests. | Signature edit, add import, rename symbol, Python body editing, AST-level syntax validation (brace-balance only). |
| B08 Action Graph / test impact | **implemented core** | `forge-verification/src/action_graph.rs`: `plan_test_impact` (explicit → compiler/build manifest → codegraph references → naming conventions; unknown expands to all), `plan_action_graph` (Generate/Compile/Check/Test nodes with dependencies, snapshot/env/args `BuildFingerprint`), `execute_action_graph` (dependency-order execution, failed-dependency skipping, persistent cache in `verification_cache` under `action:<fingerprint>`, cached rerun after input change), `EvidenceStamp`/`invalidation_reasons`, CLI `forge actions plan|impact|run`; Sanguo materialized-copy experiment (2 tests cached 2/2 on repeat). | No compiler-derived dependency graph (manifest-directory heuristics), no action-level resource leasing inside the action runner (verification engine retains leases for its own runs). |
| C01 Agent Genome | **implemented core** | Agent genome reuses existing `AgentRevision`; `forge evolution propose-agent` clones the active revision, applies enable/disable skill, context policy, model policy or instruction mutations, stores revision `N+1` inactive (`insert_agent_revision_only`), records baseline/candidate in the proposal; promotion activates revision, rollback restores baseline. | Additional mutation kinds (tools/knowledge refs) and automatic genome mutation search. |
| C02–C07 Evolution | **implemented core** | Opportunity aggregation; proposals for Agent/Team/Knowledge/Skill and generic config targets; experiments/samples via `compare_evaluations` + `PromotionDecision`; explicit approval for `awaiting_approval`; `promote`/`rollback` with active revision pointers + promotion records for **every** target kind: Agent/Team activate revision rows, Knowledge activates/deprecates experiences, Skill writes an overlay under `<data_dir>/skills/<id>/` with history/rollback to builtin baseline (CLI `load_skill_registry` overlays it), Workflow/Tool/Provider/ContextPolicy/RuntimeComponent persist immutable revision files under `<data_dir>/evolution/configs/<kind>/<id>/r<N>.json` and expose `active_config`; CLI `propose-skill|propose-config|active-config`; NSH 进化中心 (scan, approve/reject, rollback). | Generic config targets are approved configuration artifacts for consumers to read via `active_config`; there is no automatic mutation of tool allowlists (ADR-020 forbids auto-expanding permissions) or external provider credentials. |
| D01–D07 Forge Lab | **implemented core** | Migration `0020`; `LabService` forks layers, materializes isolated slots, builds via `ProcessSupervisor` under the macOS Seatbelt sandbox by default (`forge-environment::sandbox` with deny-default profile, restricted file-content reads and writes; `--no-sandbox` opt-out), stores logs in CAS/artifact metadata, creates versioned `RuntimeBundle` manifests (binary/Pi runtime dist/protocol/snapshot; copies host Pi runtime dist into slot when the snapshot omits gitignored `dist/`), explicit-approval `promote_bundle`/`rollback_bundle`; `LabHarness` + `SubjectRuntime` implementations with optional sandboxed command subjects; CLI + NSH 实验室 approval UI; real self-build `cargo build -p forge-cli --offline` inside a sandboxed Lab slot succeeded and candidate `doctor` reported 19 migrations/node/pi runtime ok. | Sandbox targets macOS Seatbelt only (non-macOS returns Unsupported); relies on `/usr/bin/sandbox-exec`; `FORGE_SANDBOX_READ_ROOTS` / `SandboxSpec::readable_roots` extend read-only toolchain roots; no automatic first-improvement orchestration. |
| NSH Fabric/Evolution/Lab workspaces (§56–§61) | **implemented core** | `ui-native/src/engineering/` routes `/fabric/snapshots|layers|layer/fork|layer/write|layer/diff|materialize`, `/graph/context`, `/evolution/*`, `/lab/*`; sidebar 工程 / 进化 / 实验室; `FabricView`, `GraphView`, `EvolutionView`, `LabView`; store slices `state/{fabric,graph,evolution,lab}.ts`; `nsh check` clean; route test; `nsh run .` built, connected to dev server (visual screenshot blocked by macOS screen-recording/accessibility permissions on this host). | No visual canvas for graph neighborhoods (context list), no pagination/virtualization for huge lists, UI editing is single-file text staging only. |

## CLI additions

```bash
# Project snapshots (CAS trees/blobs)
forge fabric capture [--workspace DIR] [--full] [--include-ignored] [--parent SNAPSHOT] [--json]
forge fabric snapshots [--workspace DIR] [--limit N] [--json]
forge fabric show <snapshot-id> [--json]
forge fabric diff <from-snapshot> <to-snapshot> [--json]
forge fabric read <snapshot-id> <path>
forge fabric verify <snapshot-id> [--json]
forge fabric staging-clean [--older-than-ms N]
forge fabric gc [--grace-ms N] [--dry-run] [--json]

# Logical workspace layers (B03/B04/B06/B07)
forge fabric layer fork <snapshot-id> [--owner NAME] [--json]
forge fabric layer list [--base SNAPSHOT] [--json]
forge fabric layer show <layer-id> [--json]
forge fabric layer stat <layer-id> <path> [--json]
forge fabric layer read <layer-id> <path>
forge fabric layer write <layer-id> <path> (--text T | --content-file FILE) [--expected HASH] [--mode OCTAL] [--json]
forge fabric layer replace-symbol-body <layer-id> <path> <symbol> (--body T | --body-file FILE) [--json]
forge fabric layer delete <layer-id> <path> --expected HASH
forge fabric layer diff <layer-id> [--json]
forge fabric layer checkpoint <layer-id> [--json]
forge fabric layer discard <layer-id>
forge fabric layer materialize <layer-id> --to DIR [--json]
forge fabric layer context <layer-id> <symbol> [--depth N] [--max-tokens N] [--json]

# Execution manifests & observations
forge manifest show <run-id> [--json]
forge manifest list [--limit N] [--json]
forge observations collect <run-id> [--json]
forge observations analyze <run-id> [--json]
forge observations list [--run ID] [--kind KIND] [--limit N] [--json]

# Independent evaluation
forge evaluate prepare <fixture-dir> <workspace-dir>
forge evaluate fixture <fixture-dir> --workspace DIR [--variant ID] [--execution-failed] [--json]
forge evaluate compare <samples.json> --baseline NAME --candidate NAME [--min-samples N] [--allow-regressions N] [--no-approval] [--min-improvement F] [--primary-metric M] [--json]

# Evolution Engine (Slice B)
forge evolution scan|opportunities [--limit N] [--json]
forge evolution proposal create --target-kind KIND [--target-id ID] --hypothesis TEXT [--change JSON] [--risk LEVEL] [--json]
forge evolution propose-agent <agent-id> --hypothesis TEXT --mutation JSON [--opportunity ID] [--json]
forge evolution propose-team <team-id> --hypothesis TEXT --mutation JSON [--opportunity ID] [--json]
forge evolution propose-knowledge --title T --rule R --hypothesis H [--scope JSON] [--opportunity ID] [--json]
forge evolution proposals [--limit N] [--json]
forge evolution experiment create <proposal-id> [--spec JSON] [--json]
forge evolution experiment sample <experiment-id> --fixture ID --variant ID [--repetition N] [--execution-failed] [--checks-failed] [--task-failed] [--duration-ms N] [--metrics JSON] [--json]
forge evolution experiment compare <experiment-id> --baseline NAME --candidate NAME [--min-samples N] ... [--json]
forge evolution experiments [--proposal ID] [--json]
forge evolution promote <proposal-id> --approved-by NAME [--scope-kind global] [--scope-id *] [--json]
forge evolution rollback --target-kind KIND --target-id ID --approved-by NAME [--json]
forge evolution active|promotions [--json]

# Action Graph / test impact (B08)
forge actions plan --workspace DIR [--level L2] [--changed a,b] [--snapshot ID] [--json]
forge actions impact --workspace DIR --changed a,b [--json]

# Forge Lab (Slice C)
forge lab candidate create --snapshot SNAP [--slot DIR] [--json]
forge lab candidate write <id> <path> (--content T | --content-file FILE) [--json]
forge lab candidate materialize <id> [--json]
forge lab candidate build <id> [--program PROG] [--arg A]... [--binary-rel PATH] [--timeout SECS] [--json]
forge lab candidate show <id> | candidates [--json]
forge lab bundle create <candidate-id> --target ID --label LABEL --version VERSION [--json]
forge lab bundles [--target ID] [--json]
forge lab promote <bundle-id> --approved-by NAME [--json]
forge lab rollback --target ID --approved-by NAME [--json]
forge lab active --target ID [--json]
forge lab harness --fixture DIR --workspace DIR --subject-kind command|candidate|installed|mock|replay [--program PROG] [--arg A]... [--prepare] [--json]
```

`forge run` / `forge team` additions (automatic):

- Capture a start `ProjectSnapshot` (failure logs a warning and records an explicit
  `unavailable` reason instead of aborting the run).
- Persist an `ExecutionManifest` after the Pi session is created (and before team
  task execution).
- After completion, capture an incremental end snapshot, compute `SnapshotDiff`,
  and append a `run.change_set` durable event with the change list/fingerprint.
- Deterministically collect observations for the run.

## Engineering Graph tool `engineering_context`

`engineering_context` is a high-level tool over `EngineeringGraphService`:

```json
{"symbols": ["OrdersSheet"], "files": [], "include": ["definition", "consumers", "tests"], "objective": "wire orders", "depth": 2, "max_tokens": 2000}
```

Returns `{metadata: {providers, freshness, incomplete_reasons, ...}, results: [GraphContext...], symbols_not_found, truncated, objective}`.
`codegraph_context` and `codegraph_impact` remain available. Local provider
metadata explicitly states its limitation (syntax-level symbols and identifier
references; no compiler/LSP call resolution) so absence of references is never
presented as complete semantic proof.

## Deterministic foundation fixtures

`benchmarks/fixtures/foundation/`:

| Fixture | Category | Independent check |
|---|---|---|
| `large-json` | data | summary of a single-line JSON file; source file hash must stay unchanged |
| `repeated-file-queries` | source-exploration | combine two files without repeated exploration |
| `symbol-exploration` | codegraph | `context.json` with symbol, consumers and related tests |
| `concurrent-edits` | workspace | two independent file edits both applied |
| `interrupted-file-modification` | recovery | recovered state file and removed temporary file |
| `runtime-protocol-compat` | runtime | tool-list compatibility summary metadata |

Each fixture keeps `source/` (copied to the workspace) separate from `evaluator/`
and `evaluator.toml` (never copied into the workspace; commands receive
`{workspace}` and `{evaluator}` placeholders). A fixture is rejected if
`independent = false`, if a command is missing, or if a declared
`required_checks` id is not defined.

## Source map (actual modules)

- **CAS / snapshots**: `crates/forge-artifacts/src/cas.rs`, `lib.rs`;
  `crates/forge-store/src/fabric.rs`; `migrations/0017_fabric_foundation.sql`.
- **Engineering Graph**: `crates/forge-codegraph/src/lib.rs`;
  `crates/forge-tools/src/lib.rs` (`engineering_context`); `runtime/pi/src/runtime.ts`.
- **Execution Manifest**: `crates/forge-domain/src/execution.rs`;
  `crates/forge-application/src/execution_manifest.rs`, `app.rs`; `apps/cli/src/main.rs`.
- **Observations**: `crates/forge-domain/src/observations.rs`;
  `crates/forge-application/src/observations.rs`;
  `crates/forge-store/src/fabric.rs`; `apps/cli/src/foundation_cli.rs`.
- **Independent evaluation**: `crates/forge-evaluation/src/independent.rs`;
  `benchmarks/fixtures/foundation/`; `apps/cli/src/foundation_cli.rs`.
- **Fabric CLI**: `apps/cli/src/fabric_cli.rs`.
- **Virtual workspace / materializer / overlay**: `crates/forge-domain/src/fabric.rs`;
  `crates/forge-workspace/src/virtual_ws.rs`, `materialize.rs`;
  `crates/forge-codegraph/src/overlay.rs`, `edit.rs`; `migrations/0018_virtual_workspace.sql`.
- **Evolution**: `crates/forge-domain/src/evolution.rs`; `crates/forge-store/src/evolution.rs`;
  `crates/forge-application/src/evolution.rs`; `apps/cli/src/evolution_cli.rs`;
  `migrations/0019_evolution.sql`.
- **Action Graph**: `crates/forge-verification/src/action_graph.rs`;
  `apps/cli/src/actions_cli.rs`.
- **Forge Lab**: `crates/forge-domain/src/lab.rs`; `crates/forge-store/src/lab.rs`;
  `crates/forge-application/src/lab.rs`, `lab_harness.rs`;
  `apps/cli/src/lab_cli.rs`; `migrations/0020_lab.sql`.
- **NSH workspaces**: `apps/desktop/ui/ext/ui-native/src/engineering/`;
  `apps/desktop/ui/src/state/{fabric,graph,evolution,lab}.ts`; `apps/desktop/ui/src/components/{Fabric,Graph,Evolution,Lab}View.tsx`;
  `apps/desktop/ui/src/components/Sidebar.tsx`.
- **Existing modules reused**: `ToolGateway` (authorized edits/hash guard),
  `VerificationEngine` (targeted verification), `forge-observability`
  (`build_run_report`, `analyze_waste`), `forge-knowledge` (retro/evolution),
  `forge-workspace` backends, `forge-provider-sdk` discovery/verification/context
  providers, `forge-environment` preflight/supervision.

## Verification performed in this environment

- `cargo test --workspace`: **222 passed, 0 failed** across 45 test binaries/suites; `cargo check --workspace --all-targets` emits **0 warnings**.
  New tests cover CAS tree/snapshot/dirty capture/diff/verify/GC/staging, graph
  service and `engineering_context`, observations/detectors, independent
  evaluator/fixtures/comparison/promotion gate, the Step 4 vertical slice,
  virtual workspace layers/transactions, materializer slot sync, GraphOverlay,
  semantic body editing and `replace_symbol_body`, evolution opportunities/
  proposals/experiments/promotion/rollback (Agent/Team/Knowledge), Action Graph
  test-impact priority/expansion/fingerprints/evidence invalidation, Lab
  candidate materialize/build/bundle/promote/rollback, Lab subject harness
  contracts, and CLI/evolution/lab smoke tests.
- `cargo test --manifest-path apps/desktop/ui/ext/ui-native/Cargo.toml`:
  **11 passed, 0 failed** (includes engineering route JSON-shape test).
- `pnpm build:runtime` clean; `pnpm --filter @forge/pi-runtime test`: **5 passed, 0 failed**.
- `cd apps/desktop/ui && nsh check`: **No type errors** (ui-native + nsh-shadcn build OK).
- Tool parity: `TOOL_NAMES` 21 == base runtime `TOOL_SCHEMAS` 21 (`engineering_context`, `replace_symbol_body` added); Context Mode adds 6 opt-in `ctx_*` schemas in both Rust (`CONTEXT_TOOL_NAMES`) and `runtime/pi/src/context-tools.ts` (see `docs/CONTEXT_MODE.md`).
- CLI smoke: `forge fabric capture/diff/read/verify/gc`, `forge evaluate prepare`,
  `forge evaluate fixture` (baseline fails acceptance with exit 1, candidate passes
  with exit 0), `forge evaluate compare` returns decision `Promote` for a faster
  non-regressing candidate.
- `forge doctor` after migration `0020` reports **19 migrations applied**.
- Real Sanguo experiment (Loop A, read-only source tree): snapshot `9f85772d…`
  with 440 files (411 dirty + 25 untracked), CAS integrity ok; virtual layer
  semantic edit + new consumer + signature change showed overlay context/
  invalidation; checkpoint and materialization produced 441 files; Sanguo file
  hashes unchanged (`orders.tsx 692b627f…`, `game.ts 07d9b16b…`).
- Sanguo materialized-copy Action Graph experiment: `.agent/project.toml` declared
  `orders-game`, `sanguo-core`, `ui-and-ios`; `actions impact --changed
  app/src/screens/orders.tsx` selected `orders-game` (explicit) + `ui-and-ios`
  (codegraph: `app/ios.test.tsx`, `app/ui.test.tsx`); `ext/sanguo-core/src/lib.rs`
  selected `sanguo-core` (compiler/build manifest); unknown `docs/unknown.md`
  expanded to all 3 targets; `actions plan --level L2 --snapshot 5979dc86…`
  produced snapshot-keyed action nodes.
- Sanguo Evolution experiment (data dir `/tmp/forge-sanguo-adv/data`):
  `propose-agent builtin:nsh-engineer` created inactive revision 2; 2 paired
  fixtures (symbol-exploration 1200→900ms, large-json 1800→1400ms) compared to
  `Promote`; promote switched active rev 1→2 (generation 1); rollback restored
  rev 1; knowledge proposal (`nsh test` single-file constraint) promoted to an
  active experience and rolled back to deprecated.
- Sanguo Lab experiment: forked candidate from snapshot `9f85772d…`, wrote
  `app/src/sanguo_lab_probe.ts`, materialized 441 files to `data/lab/slots/<id>`,
  built with a deterministic stub command (exit 0, log blob in CAS), created
  runtime bundle `sanguo-nsh#1` (`0.1.0-lab`), promoted with approval, created
  bundle `#2` (`0.1.1-lab`), promoted to generation 2 and rolled back to `#1`
  (generation 3); Sanguo source hashes stayed unchanged.
- Lab harness with real Forge binary: `forge codegraph context` wrapped by a
  subject command on the `symbol-exploration` fixture scored `execution_success
  = true, checks_passed = true, task_success = true` (wall 1298ms); mock subject
  reported execution success but independent acceptance failed (`task_success =
  false`, exit 1).

- **Self-project Lab build (real build)**: captured the refactored thunder workspace (378 files) as snapshot `a6125f94…`, forked/materalized candidate `3b810b99…`, built `cargo build -p forge-cli --offline` inside the slot under the macOS sandbox (exit 0, 7.6 s, binary 41,077,368 B, BLAKE3 `390e27a1…`); the slot binary ran `doctor` with `database: 19 migrations applied`, node and copied Pi runtime ok; two runtime bundles created (`forge#1` promoted, `forge#2` with host-fallback Pi runtime promoted to generation 2 after allowing re-bundling a promoted candidate); rollback returned to `forge#1` at generation 3. Lab harness with the candidate binary (sandboxed) on `symbol-exploration`: `execution_success=true, checks_passed=true, task_success=true` (wall 389 ms).
- **Action Graph cache (real run)**: `forge actions run` on the materialized Sanguo copy with `--changed app/src/screens/orders.tsx` executed 2 test actions (passed), and the second identical run reported `cached=2/2` from the persistent cache.
- **Evolution all targets (CLI)**: `propose-skill` → experiment → promote wrote `skills/review-changes/SKILL.md` and `forge skills list` showed the overlay; rollback removed the overlay back to the builtin baseline; `propose-config context_policy global` promoted and `active-config` returned `{"max_items":4}`.
- **macOS Seatbelt shift-left hardening**: sandbox is now macOS-only, default-on for Lab builds and Forge-harness subjects (`--no-sandbox` opt-out), `forge doctor` reports `ok sandbox: macOS Seatbelt (/usr/bin/sandbox-exec)`, and tests verify strict read/write/network policy (writes outside roots and reads of sibling/evaluator files denied; socket connect returns `Operation not permitted`). Lab builds get a slot-only writable root plus a slot-local `TMPDIR` (toolchain/Cargo homes are read-only; `--allow-network` / `BuildSpec.allow_network` is recorded in the manifest as `network_allowed`), and `create_runtime_bundle` refuses unsandboxed builds or binaries whose BLAKE3 no longer matches the build-recorded artifact. A fresh candidate built `cargo build -p forge-cli --offline` (exit 0, 1 artifact, `sandboxed=true`, 59.2 s) under the narrowed profile (process/Mach allowlist); Lab harness with a sandboxed candidate still reports `task_success=true`. `FORGE_SANDBOX_READ_ROOTS` provides an explicit read-only escape hatch for extra toolchains.
- **Real-model benchmark (opt-in)**: `forge run --provider magpie --model mistral/mistral-5-flash` on a prepared `symbol-exploration` workspace wrote valid `context.json`; independent evaluator returned `execution_success=true, checks_passed=true, task_success=true` (run usage in=405 out=118, cache_read=5120, latency 2170 ms). Credentials came from the local Pi auth store; no secrets are stored in the repo.

## Known limitations and deviations

- No SQLx migration; storage remains `rusqlite` with the existing single writer.
- Content ids are BLAKE3 hex TEXT in DB (shared with artifacts), not `[u8;32]` BLOB.
- Tree names are UTF-8; non-UTF-8 paths are skipped and reported in snapshot metadata.
- Snapshot capture reads every selected file; no file-watcher/mtime incremental cache,
  no git object reference storage kind, no external pinned blobs (`BlobStorage` variants
  beyond uncompressed local blobs are not implemented).
- `ObjectStore` and `ArtifactStore` share `objects/b3/` and `cas_objects`; existing
  artifacts created before migration `0017` get a `cas_objects` row only when imported
  again. GC treats all `artifacts` rows as roots, so old artifacts are not deleted.
- Independent evaluator executes fixture commands as local processes; Lab subjects and
  builds run under macOS Seatbelt (`sandbox-exec`) by default with `--no-sandbox` as an
  explicit opt-out (`--allow-network` / `BuildSpec.allow_network` allows network when
  needed and is recorded in the manifest). The profile
  denies network and file writes outside explicit roots and restricts file-content
  reads to system/SDK/toolchain roots, writable roots and the executable directory
  (metadata remains readable for path traversal; `~/.ssh` / `~/.aws` contents are
  denied). The base profile follows mature OSS Seatbelt profiles (Codex /
  Anthropic sandbox-runtime): narrow `process-exec`/`process-fork` rules,
  same-sandbox signal/info targets and an explicit Mach service allowlist instead
  of wildcard `process*`/`mach-lookup`. Seatbelt is a safety mechanism, not a hard
  security boundary (no mount/PID/network namespaces or rootfs remapping); truly
  adversarial code should run in a VM such as apple/container or Lima. The sandbox
  targets macOS only (other platforms return `Unsupported`).
- Promotion gate is deterministic/paired; statistical confidence intervals and
  multi-iteration randomization are deferred.
- Evolution rollback toggles between current and previous revision for Agent/Team/Skill/
  config targets (the pointer records `previous = old active`); Knowledge rollback
  deprecates the experience without deleting rows. Skill overlays live in
  `<data_dir>/skills` and are merged by the CLI skill loader; the NSH runtime path
  currently uses the same CLI-built context for runs.
- Generic Workflow/Tool/Provider/ContextPolicy/RuntimeComponent evolution targets store
  approved revision artifacts and expose `active_config`; they do not automatically
  rewrite tool allowlists, provider credentials or runtime bundles (runtime bundles
  are owned by Lab; ADR-020 forbids permission expansion).
- Action Graph fingerprints and caches actions in the existing `verification_cache`
  table (`action:` prefix); there is no compiler-derived dependency graph or action
  scheduler with resource leases (the verification engine owns leases for its runs).
- Lab candidate builds use a sandbox when `--sandbox` is passed; generated Pi runtime
  dist fallback copies from the host when the snapshot omitted gitignored build outputs.
- VirtualWorkspace supports file-level overlay/rename/delete, not explicit directory
  entries; GraphOverlay freshness is overlay-wide rather than per-symbol; semantic edit
  handles brace bodies only (no signature/import/rename).
- NSH pages are read-mostly with layer creation and single-file text staging; there is
  no graph neighborhood canvas or list virtualization yet. `nsh run .` connected to the
  dev server, but screenshots could not be captured on this host because macOS screen
  recording/accessibility permissions are denied to the terminal.

## Suggested next round

- Run real-model paired benchmarks on the full Sanguo headless fixtures where the
  iOS/NSH test environment and credentials are available (the foundation fixture
  real-model run is recorded above).
- Add per-symbol graph freshness and a compiler-derived action dependency graph if
  needed; extend Seatbelt read roots through `FORGE_SANDBOX_READ_ROOTS` for exotic
  toolchains.
