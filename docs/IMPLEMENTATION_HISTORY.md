# Implementation history

Chronological implementation notes moved out of the [README](../README.md) to keep it focused. Current behaviour and entry points are documented in the linked design records.

## v0.3 implementation additions

- **Typed state machine** (`forge-core::state_machine`): `TaskTransition` + `transition()` rejecting illegal jumps (e.g. Running → Succeeded without verification, Cancelling → Cancelled only), `TaskStatus::Cancelling`.
- **Progress / failure analysis** (`progress`): snapshot fingerprints, oscillation/repeated-failure/no-progress/excessive-cost detection, remediation mapping.
- **Metrics** (`metrics`): execution spans, wall-clock union across parallel agents (interval merge), duplicate read fingerprints.
- **Context Engine** (`context`): `ContextItem` + token budget, mandatory overflow error, relevance×confidence ranking, untrusted-reference framing, context manifest output.
- **Skill Registry** (`skills` + `resources/skills/*`): SKILL.md frontmatter + manifest.toml, phase selection, token caps; `forge skills list`; CLI run now assembles system prompt through assembled context instead of string concatenation.
- **Transactional state+event**: `runs` transition/insert and durable `events` row commit in one SQLite transaction.
- **Recovery entry**: `forge recover [--mark-paused] [--resume RUN_ID]` detects interrupted runs, shows their durable phase/generation/checkpoint/lease state, and requires explicit human decision instead of auto-restarting. `--resume` rehydrates the run from its last safe checkpoint.

## v0.3 second pass

- **Actor scheduler**: new `crates/forge-execution` with `SchedulerHandle` (bounded mpsc + oneshot) and `SchedulerActor` (JoinSet children, never awaits an agent directly). `forge team` now submits through the Actor.
- **Terminal tools + Planning**: Rust `submit_plan` validates `ProposedPlan` (camelCase, deny unknown fields, duplicate ids, unknown deps, cycles via Kahn, unsafe scopes, unmapped acceptance) and persists `plan_revisions`; `submit_result` validates status/summary and stores a checkpoint. Tool schemas added to TS adapter.
- **Edit journal + checkpoints**: every write/edit records an `intent` row before the write and `applied` + checkpoint after; `forge recover --workspace DIR` reconciles unfinished intents by comparing current content hash against before/after (applied / not applied / conflict) and never replays writes.
- **In-flight verification dedup**: identical input fingerprints share one running verification job via `watch` channels; followers return `deduplicated=true` without re-running commands.
- **Mock / Replay Runtime**: `forge_runtime::mock` scripted `MockRuntime` (text/delay/tool/failure/complete, cancel, ToolHandler routing) and JSONL replay parser/player (no real side effects).
- **CLI**: `forge recover --workspace DIR`, `forge skills list`, `forge team` via Actor.

## v0.3 third pass (remaining functional backlog)

- **Evaluation runner** `crates/forge-evaluation`: fixture.toml + verification.toml + variants/*.toml, isolated repository copy per variant, placeholder expansion `{workspace}`/`{prompt}`, independent acceptance checks, persisted in `evaluation_runs`; `forge benchmark --fixture DIR [--variant ID]`.
- **Plan replanning** `forge-core::replan`: `diff_plans` computes added/removed/modified/unchanged and transitive `affected` tasks for revalidation; unit tested.
- **Knowledge dependencies/invalidation**: `knowledge_dependencies` + `knowledge_invalidations`; edits to a dependency path invalidate linked knowledge; retrieval filters invalidated items; `KnowledgeService::add_knowledge_dependency/invalidate_for_path`.
- **Process-tree timeout kill**: `run_command` spawns in its own process group and kills the group on timeout.
- **NSH DTO bridge** `forge-protocol::app` + new `crates/forge-nsh`: command envelope/receipt, consistent transactional snapshot (cursor + projects + runs read in one SQLite transaction), `events_since` cursor paging, dispatch create/cancel run; tested.

## Execution correctness / observability pass

- **Observability crate** (`forge-observability`): span kinds, span recording from ToolGateway into `execution_spans`, wall-clock interval union, RunReport aggregation (wall/cumulative/by-kind, tool calls, duplicate reads/commands, edit conflicts, verification outcomes). CLI `forge inspect <run-id>` and `forge doctor`.
- **Execution invariants** (`forge-execution::invariants`): `ExecutionIdentity`, `ActiveExecution::accepts_event` (identity/generation, sequence ordering, single terminal, post-cancel rejection), `InvocationRegistry` (one active invocation per session), cancellation stage progression; DB partial unique index prevents two active attempts per task.
- **ChangeSet** (`forge-workspace::changeset`): per-task created/modified/deleted changes chained from edit entries with deterministic fingerprint.
- **Verification escalation rules**: `.agent/project.toml` `[[verification.rules]]` paths + `minimum_level` raise effective L1–L5 based on changed paths (e.g. contracts/** → L4).
- **Adaptive execution assessment** (`forge-execution::adaptive`): heuristic Chat/Direct/Focused/Planned/Team recommendation without extra model calls.
- **Quality gates** (`forge-execution::gate`): required-gate completeness and precedence aggregation.

## Mission, storage lifecycle and benchmark repetitions

- Mission/Handoff: `missions` + `mission_handoffs` tables, `MissionService` (create/list/handoff/resume context bounded to objective + latest handoff), CLI `forge mission create|list|handoff|resume`.
- Storage lifecycle: `forge storage inspect` (db/session/worktree/orphan inventory), `forge storage gc [--dry-run]` deletes only unreferenced session dirs + `PRAGMA optimize`, never referenced artifacts; tested.
- Benchmark repetitions: fixture `repetitions` runs each variant repeatedly, reports pass rate and average duration; stores every attempt.
- Spans recorded by ToolGateway and inspectable with `forge inspect <run-id>`; `forge doctor` checks DB migrations/Node/Pi entry.

## Project index, mission automation, verification DAG nodes

- Project Model index (`forge-project::index`): Cargo/npm workspace component discovery, incremental content-hash file indexing, symbol extraction (Rust/TS/JS/Python/Go), SQLite tables `indexed_files/project_components/project_symbols/project_index_meta`, ToolGateway edit invalidation; CLI `forge project index|inspect|symbols <query>` (verified on repo: 103 files, 17 components, 800 symbols).
- Mission automation: `forge run --mission ID` injects handoff context and auto-records handoff; `forge team --mission ID` auto records remaining failed tasks.
- Shift-left per-task verification: `forge team --verify-nodes L1..L5` runs VerificationEngine inside each write task workspace before commit/merge/finalize (skipped when no checks are discovered); graph expansion helper `expand_with_verification` remains tested in `forge-execution`.
- Retention GC: `[retention] session_days/evaluation_days` in `<data>/config.toml`; `forge storage gc` removes only aged orphan session dirs and expired evaluation records (`--dry-run` supported, tested).
- NSH bridge: added `OpenProject`, `RecoverRun`, `ResumeRun` commands; UI run detail shows observability metrics summary; NSH check passes.

## Remote host and provider SDK

- Provider SDK (`forge-provider-sdk`): `DiscoveryProvider` / `VerificationProvider` / `ContextProvider` traits, built-in Cargo + npm verification/discovery providers and README/architecture context provider, `.agent/providers.toml` enable/disable; VerificationEngine fallback now uses the registry; CLI `forge providers list`.
- Remote Host (`forge-host`): token-authenticated HTTP/1.1 JSON host exposing `/health`, `/snapshot`, `/events?cursor=&limit=`, `POST /command` using `CommandEnvelope`/`CommandReceipt`; CLI `forge serve --listen 127.0.0.1:7878 --token T`; tested with real TCP requests (401 without token, 200 health, OpenProject dispatch, snapshot cursor).

## Usable NSH workbench

`apps/desktop/ui` is now an end-to-end workbench (no terminal needed): 打开项目 (native folder picker), task input box, 发送 starts a real Pi Agent run with streaming text/tool steps, 运行状态, per-run events/metrics, and run history with refresh. 项目/模型默认走 Pi 首可用模型，写工具在项目根目录内自动允许，受 ToolGateway 路径与哈希冲突保护。
