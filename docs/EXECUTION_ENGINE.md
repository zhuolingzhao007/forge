# Forge Execution Engine 2.0 — Implementation Record

This document maps the Execution Engine 2.0 refactor plan (PERF-001 … PERF-058) to the
code in this repository, lists the exact verification commands, and calls out what is
wired end-to-end versus what exists as a tested library capability or an approximation.

## Architecture (what actually runs)

```
CLI run / team ──► preflight + reference registry + process reconcile (forge-environment)
      │
      ├─ DAG scheduler (forge-execution): weighted critical-path order, affinity tie-break,
      │  file ownership leases, per-run resources
      │
      ├─ Worker session pool (forge-intelligence::WorkerPool) ──► Pi sessions (runtime/pi)
      │      stable system prefix + per-task ContextPack (forge-context)
      │      Run Fact Store (facts.json) + Contract Registry (contracts.json)
      │      ProbeManager / ProgressTracker / VerificationFeedback
      │
      ├─ ToolGateway (forge-tools): write scope, hash guard, source tools, read dedup,
      │      ResourceCoordinator leases, ProcessSupervisor journal + process-group timeout,
      │      shared-cache mutation guard, command constraints
      │
      ├─ VerificationEngine (forge-verification): resource leases, process supervision,
      │      diagnostics aggregation, check-level + plan-level cache, in-flight dedup
      │
      └─ Observability (forge-observability): model/tool/task spans, waste analysis,
         critical path, compare; CLI `forge run profile|critical-path|waste|tools|timeline|compare`
```

No new SQLite migration was added: process journals, facts, contracts and model stats are
JSON files under `$FORGE_DATA_DIR`; timings ride the existing `execution_spans` and
`tool_calls` tables. Existing uncommitted behavior (read_file caps, no-edit failure,
submitted status handling, worktree isolation) is preserved and covered by tests.

## Phase 1 — deterministic waste removal

| Item | Implementation | Where |
|---|---|---|
| PERF-001 model request timing | Pi adapter derives `requestId`, start/first-token/total/generation ms, token counts, cache read/write, stop reason, tool-call count from `message_start` / `message_update` / `message_end`; unavailable fields stay `null`. CLI records one `model_inference` span per usage event. | `runtime/pi/src/runtime.ts`, `apps/cli/src/main.rs` (`record_model_usage`), `forge-observability::record_model_span` |
| PERF-002 tool timing/waiting | Tool calls already record duration + spans; `run_command` metadata now carries `duration_ms`, `resource_wait_ms`, `resources`; resource wait is summed in reports. Queue/approval waits before command start are not separately timestamped. | `forge-tools/src/lib.rs`, `forge-observability` |
| PERF-003 process supervisor | `ProcessSupervisor`: own process group, `kill_on_drop` as auxiliary only, bounded timeout → SIGKILL group → reap, stdout/stderr piped and drained independently, journal record `(pid, pgid, start_token)`. Used by ToolGateway `run_command` and verification checks; Pi runtime retains its own bounded shutdown. Windows uses `taskkill /T /F` fallback (not tested here). | `crates/forge-environment/src/supervisor.rs` |
| PERF-004 startup reconcile | `forge run`, `forge team` and `forge recover` reconcile `<data_dir>/process-journal/*.json`: only entries whose live pid + start identity match are TERM→KILLed; mismatches are reported unknown and left alone; dead entries are removed. Never scans or blanket-kills. | `ProcessSupervisor::reconcile`, tests in supervisor module |
| PERF-005 NSH test lock | `ResourceCoordinator` classifies `nsh test` as host resource `nsh_test` (capacity 1) and `--target ios` adds `ios_simulator`; capacity-1 resources take an in-process semaphore plus a cross-process `File::try_lock` advisory lock under `$FORGE_LOCK_DIR` (default `$TMPDIR/forge-resource-locks`). Async, cancellable waiting; sorted acquisition. | `crates/forge-environment/src/resources.rs` |
| PERF-006 shared build protection | `cargo build/test/check/clippy/run` → workspace-scoped `cargo_target` (canonical cwd or `--target-dir`); `nsh build/check/run` → host `nsh_build`; `swift` → workspace `swift_build`; `xcodebuild` → host `ios_simulator`; project `[[command_resources]]` overrides. | `ResourceCoordinator::classify`, `from_config` |
| PERF-007 no moving caches | `shared_cache_violation` blocks mutating programs/shells touching `~/.cargo/targets`, `~/.cargo/registry`, `~/.cargo/git`, pnpm store or NSH cache, while allowing toolchains themselves to write them. Enforced in `run_command`. | `forge-environment/src/config.rs`, `forge-tools/src/lib.rs` |
| PERF-008 reference registry | `[[references]] id/path/kind/access/required` in `.agent/project.toml`; validates relative paths, read-only access, required presence; worktree preparation symlinks declared sources instead of copying ignored files. | `crates/forge-environment/src/references.rs` |
| PERF-009 `.ref` read-only access | `read_reference` lists directories or reads files with the normal chunk/hash/dedup behavior; `write_file`/`edit_file` refuse paths inside references. | `ToolGateway::read_reference`, `ensure_not_reference` |
| PERF-010 preflight | `preflight()` validates TOML, required references, declared command programs on PATH and command constraints before a run; wired into `run`, `team`, and `doctor --workspace`. | `forge-environment/src/preflight.rs`, `prepare_execution_environment` |
| PERF-011 command registry + arg validation | Configured commands validated at plan/execute/run_command; built-in rule rejects `nsh test --target ios --width/--height`; project `[[constraints]]` adds deterministic forbidden-argument rules. | `forge_environment::validate_command` |
| PERF-012 preserved fixes | `read_file` 500-line/16k-char caps, charCapped/nextOffset, BLAKE3 expected_hash, implement-task no-edit failure, `submit_result` blocked/failed override — existing tests retained. | `forge-tools`, `apps/cli`, `runtime/pi` |

## Phase 2 — fewer model requests

- **PERF-013..019 source tools**: `inspect_file`, `read_files` (≤10 files, per-file limits,
  32k total cap), `read_ranges` (≤20 ranges, line-numbered), `query_json` (query/pointer,
  compact previews; handles minified JSON without full context), `get_file_outline`
  (reuses `forge_project::extract_symbols`), `read_symbols` (brace/indent body extraction),
  `get_public_api` (file or directory), `read_reference`. All exposed in `TOOL_NAMES` and
  the Pi allowlist schema; validated by unit tests.
- **PERF-020 read dedup**: per-session ledger of `(tool, path, offset, limit) -> hash`;
  an identical read of unchanged content returns a short `[unchanged read]` notice that
  keeps the whole-file `sha256` for edits; `force=true` bypasses; edits change the hash.
- **PERF-021 fact store**: `forge-intelligence::FactStore` (JSON at
  `$DATA_DIR/runs/<run>/facts.json`), dedup by normalized statement, invalidated by changed
  paths, seeded from project knowledge and task outcomes, injected into ContextPack.
- **PERF-022 context pack**: layered `must` (objective, write scope, contracts,
  verification) + prioritized optional (acceptance, facts, handoffs, references, notes)
  under a token budget; stable system prefix built separately via `stable_system_prefix`.
- **PERF-023/024 verification feedback + diagnostics**: `aggregate_diagnostics` parses
  cargo/TS/pytest/jest-style locations, dedups by location/code/message, caps at 30, and
  returns `VerificationFeedback` stored on `VerificationResult`; printed by `forge verify`
  and team verification nodes. Since the last attempt to wire feedback into a *new* worker
  prompt is not implemented, failing verification tasks still fail rather than auto-retrying
  with the diagnostics.
- **PERF-025 probe manager**: identical successful probes bounded (default 8) and identical
  failing commands blocked after 3 failures (`PROBE_LIMIT` / `REPEATED_FAILURE`) until a
  successful write/edit resets the ledger; thresholds in `[progress]`.
- **PERF-026 no-progress detection**: `ProgressTracker` in the team event loop warns at 8
  requests without an edit and aborts the session at 18 (configurable), marking the task
  failed so a probing worker cannot loop indefinitely.
- **PERF-027 worker prompt trim**: team system prompt is now the stable role/rules/skills/
  knowledge prefix; task objective/scope/acceptance/contracts/facts/handoffs/references/
  verification live in the dynamic ContextPack prompt.

## Phase 3 — shorter critical path

- **PERF-028 contract registry**: `ContractRegistry` supports plan `contracts` + task
  `consumes` (plan JSON), frozen contracts ready immediately, duplicate id/overlapping path
  rejection, `mark_ready_for_task`, `apply_change` returning consumers to notify and
  evidence entries to invalidate. Persisted to `runs/<run>/contracts.json`.
- **PERF-029 contract dependency**: `team` adds an implicit dependency from a consumer task
  to the owner task for non-frozen contracts; frozen contracts let consumers start
  immediately. *Approximation*: readiness is tied to producer task completion, not a
  mid-task partial contract signal.
- **PERF-030 file ownership**: existing write-scope leases in the scheduler + gateway write
  scope remain the ownership mechanism; contract paths are exclusive against other contracts.
- **PERF-031 test fixture ownership**: not a separate concept; fixtures are owned through
  contract paths and task write scopes. Shared fixture paths without ordering are caught by
  the existing plan lint shared-write warning.
- **PERF-032 plan performance lint**: warnings for critical-path depth > 5, > 12 tasks, and
  implement tasks without a write scope; printed by `forge team`.
- **PERF-033 critical-path scheduler**: `TaskGraph::critical_heights()` (kind-weighted
  longest remaining chain) replaces raw downstream fan-out ordering; deterministic
  affinity tie-break added.
- **PERF-034 contract-ready dispatch**: frozen contracts start immediately; non-frozen
  consumers wait for owner completion (see PERF-029 note).
- **PERF-035 incremental integration**: worktree changes are still merged per completed
  task in the CLI; there is no separate integration coordinator or batched integration
  stage yet.
- **PERF-036/037 change notification + evidence invalidation**: implemented by
  `ContractRegistry::apply_change` (unit tested); live CLI detection of contract file
  content changes to automatically trigger it is not wired yet.
- **PERF-038 task affinity**: scheduler tie-break derives affinity from
  resource/skill/write-scope root; worker pool uses the same key (or explicit plan
  `affinity` for non-worktree tasks).

## Phase 4 — worker and build reuse

- **PERF-039/040 worker pool + session reuse**: `WorkerPool` (busy-aware slots, affinity,
  task/context budgets, failure and contract-change reset) is wired into `forge team`.
  Each worker owns one persistent Pi session (`worker-N`); a reused assignment skips
  session creation and prompts the same session with a continuation prefix + new
  ContextPack. Successful shared-workspace tasks keep the session; failures and worktree
  tasks close it. Disable with `[execution] reuse_workers = false` or
  `FORGE_REUSE_WORKERS=0`.
- **PERF-041 context delta**: `ContextDelta` structure + continuation prompt; changed-file
  and fact deltas are supported by the type and unit tests; the live CLI currently passes
  the continuation marker + new pack (not a separately computed file-level delta).
- **PERF-042 structured handoff**: `StructuredHandoff` (status, summary, changed files,
  contracts, open issues) replaces the `(objective, summary)` tuple in team summaries and
  is rendered into dependent tasks' ContextPack.
- **PERF-043 incremental verification**: plan-level cache retained; added check-level cache
  keyed by command fingerprint + workspace state so a changed plan only runs new checks,
  and cached check results are marked `cached`. No changed-path dependency graph per check.
- **PERF-044 build fingerprint**: `forge_intelligence::build_fingerprint` (command, cwd,
  tree hash, env subset) with tests; not yet used as the verification cache key (which uses
  its own git-aware workspace hash).
- **PERF-045/046 in-flight dedup**: `BuildCoordinator` single-flight with tests; verification
  keeps its existing in-flight dedup by plan fingerprint.
- **PERF-047 verification cache**: existing SQLite cache + new check-level keys.
- **PERF-048 build slot pool**: `ResourceCoordinator` host/workspace slots with advisory
  file locks.
- **PERF-049 workspace pool**: the git `WorktreePool` was removed when team isolation moved
  to LayerFS (`LayerFsRun` manages branches/workspaces per task).

## Phase 5 — model and long-term optimization

- **PERF-050/051 model router + throughput stats**: `ModelRouter` chooses by tier from
  measured success/latency/failure/tokens-per-second, persists to
  `$DATA_DIR/model-stats.json`, and is used by `forge team` when `[[models]]` tiers are
  configured in `.agent/project.toml` (falling back to the resolved/default model in the
  Standard tier). Task kinds map explore/verify/review/test/audit → Fast,
  implement → Standard, design/integrate → Strong.
- **PERF-052 prompt cache**: stable system prefix vs dynamic task suffix implemented;
  cache read/write tokens captured in model timing and reported.
- **PERF-053 output classification**: Pi computes `outputBreakdown` (tool-call JSON, code
  blocks, explanation) from the assistant message; Rust aggregates it into `RunReport`
  and `inspect`.
- **PERF-054 duplicate code generation**: waste analyzer flags identical `write_file`
  content (≥200 bytes) written to multiple paths and identical repeated edit patches.
- **PERF-055 waste analyzer**: `analyze_waste` detects duplicate reads, repeated commands,
  repeated failure loops, duplicate writes/patches, resource waits, verification reruns,
  no-edit exploration and oversized reads; CLI `forge run waste <run-id>`.
- **PERF-056 skill variant evaluation**: `evaluate_variants` scores variants by success
  rate then cost with tests; `forge skills evaluate <observations.json>` prints scores.
  There is no automatic skill-experiment runner yet.
- **PERF-057 knowledge effectiveness**: `KnowledgeService::knowledge_effectiveness` counts
  applied experiences from `evolution.applied` events and reports confidence/occurrences;
  CLI `forge knowledge effectiveness`.
- **PERF-058 regression reports**: `forge run compare <baseline> <candidate>` reports
  deltas for wall time, model requests, input/output tokens, tool calls, duplicate reads
  and estimated waste; `forge run profile` bundles report + tasks + tools + critical path +
  waste. `benchmarks/README.md` records the Sanguo fixture matrix and the approximate
  pre-refactor baseline.

## Configuration reference (`.agent/project.toml`)

```toml
[resources]
nsh_test = 1
ios_simulator = 1
cargo_target = 1

[[references]]
id = "legacy"
path = ".ref/swift-legacy"
kind = "source"
access = "read_only"
required = true

[[command_resources]]
program = "nsh"
args_contain = ["test"]
resources = ["nsh_test"]
scope = "host"

[[constraints]]
program = "nsh"
args_contain = ["test", "ios"]
forbidden_args = ["--width", "--height"]
reason = "nsh test --target ios takes its window size from the device"

[progress]
warn_requests_without_edit = 8
intervene_requests_without_edit = 18
max_identical_probes = 8
max_repeated_failures = 3

[execution]
reuse_workers = true
max_tasks_per_worker = 3
max_context_tokens = 160000

[[models]]
tier = "fast"
provider = "magpie"
model = "mistral/mistral-5-flash"

[[models]]
tier = "strong"
provider = "magpie"
model = "mistral/mistral-large"
```

Team plan `plan.json` additionally accepts `contracts` (id/owner/version/paths/frozen/
consumers/description) and per-task `consumes`, `affinity`, `acceptance`.
See `docs/execution-engine.project.toml` for a copyable example.

### Formal verification in team mode

Formal checks sit on the existing L1–L5 ladder rather than a parallel system:
L1 = `type-check`/`lint`, L2–L3 = + `targeted-test`/`test`, L4–L5 =
+ `integration-test`/`verify` and the declared `model-check` capability. All of them run
through the same `VerificationEngine` (`forge verify`, team `verify_level`, shift-left
`verifyNodes`).

- **Declare model checks** as `[[commands]]` with `capability = "model-check"` in
  `.agent/project.toml` (for example `program = "bash"`, `args = ["scripts/model-check.sh"]`,
  or a direct TLC invocation). They run at **L4/L5** in `forge verify`, the team
  `verify_level` / `verifyNodes` (shift-left) verification, and appear in the CLI team
  worker `Verification` block. `model-check` commands are skipped at L1–L3.
- **Deterministic verify tasks**: a task with `kind: "verify"` and a `skills` entry
  `verify:L2` … `verify:L5` runs Forge's verification engine at that level instead of an
  LLM worker (requires a `verify:<level>` marker; without one a `verify` task runs a
  worker agent, which defaults to the `model-check` skill). In the desktop planner, the
  planner adds such tasks for concurrency, ordering, retries, state machines, parsers or
  invariants that tests rarely reach, and sees the skill list as `Available skills`.
- **Built-in skills**: `model-check` (`phases = ["verify"]`, default for verify/test/audit
  team tasks) covers stating the property, bounds and covered files, declaring the
  `model-check` command, proving the check can fail, and keeping findings as findings.
  `verify-sync` (manual) restores a check after code changes and classifies drift vs bug.
  Model files and the coverage/sync record live inside the task write scope, e.g.
  `.agent/formal/<id>.tla`, `<id>.cfg`, `<id>.md`.

## Verification run for this refactor

```bash
PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" pnpm build:runtime
PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" cargo test --workspace
PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" pnpm --filter @forge/pi-runtime test
(cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" nsh check)
```

Observed results for this refactor: `cargo test --workspace` — 123 tests passed at the time of
this round (170 after the Forge 2.0 incremental work, 219 after the Advanced Architecture
completion rounds — see `docs/FORGE_2_0.md`, `docs/FORGE_ADVANCED.md` and `docs/ADVANCED_COMPLETION_PLAN.md`);
`pnpm --filter @forge/pi-runtime test` — 5 tests passed; `nsh check` — no type errors.
`forge doctor --workspace .` reported database/node/pi runtime ok and the expected
missing-`.agent/project.toml` preflight warning. See `benchmarks/README.md` for benchmark
data and caveats.

## Known limitations (not silently converted to success)

- Contract-ready dispatch is completion-based for non-frozen contracts; there is no mid-task
  partial contract publication.
- Live contract file-change detection does not auto-call `apply_change`.
- Incremental integration/coordinator, test-fixture ownership as a first-class object,
  worktree pool leasing in `team`, automatic failure-retry with verification feedback, and a
  skill experiment runner are not wired.
- Build fingerprint / BuildCoordinator exist and are tested but verification uses its own
  cache key and in-flight dedup; no duplicate code path.
- Scheduler task-level resources remain per-run (`TaskGraph` ResourcePool); cross-run
  contention for NSH/Cargo/simulator slots is enforced by the host/workspace
  `ResourceCoordinator` around concrete commands and verification checks.
- Model router only changes behavior when multiple `[[models]]` tiers are configured; stats
  accumulation works for a single configured model.
- Windows process-tree termination uses a `taskkill` fallback and is untested on Windows.
- The Sanguo full-migration benchmark was not re-run with live model calls in this
  refactor; pre-refactor numbers in `benchmarks/README.md` are marked non-reproducible
  approximate baselines.
- `shared_cache_violation` is a guard against cooperative workers accidentally moving
  shared caches (shell/`mv`/`rm`/`cp`/`sed -i` forms). It intentionally allows toolchains
  such as `cargo`/`node`/`pnpm` to write their own caches; a hostile script executed by
  `node /tmp/x.js` could still touch those paths, so this is not an OS sandbox.
- Team workspace isolation is unified on LayerFS (CLI `forge team`, desktop team bridge and
  `forge run --worktree`); `forge-workspace::LayerFsRun` manages per-task branches, host
  workspaces, commit/merge/publish and copy-back. `.git` is hidden in LayerFS projects on
  macOS host mode (a live `.git` on the NFS mount stalls Pi model requests and leaves
  unmount EBUSY); the real workspace keeps git. `verify-nodes` runs shift-left inside each
  write task before merge. The desktop bridge still uses its own prompt/context path
  rather than the CLI team's ContextPack, contract registry readiness and preflight.
- `ResourceCoordinator` capacity is fixed when a slot is first created in a process, and
  cross-process advisory file locking covers capacity-1 resources; capacity > 1 is
  enforced in-process only.
