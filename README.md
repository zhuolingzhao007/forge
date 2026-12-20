# Forge

Local-first software engineering agent platform (NSH + Pi SDK + Rust) implementing the Forge TDD.

```
NSH Desktop (apps/desktop/ui, Rust)     CLI (apps/cli)
        │                                    │
        └──────────────┬─────────────────────┘
                       ▼
Rust Core (forge-core / domain / storage / runtime / protocol)
  Adaptive tools, SQLite persistence, verification cache, task graph + scheduler,
  file ownership leases, resource pools, knowledge/experiences, retro, readiness audit
                       │ NDJSON JSON-RPC 2.0 over stdio
Pi Runtime (runtime/pi, @mariozechner/pi-coding-agent 0.73.1)
  multi-session, persistent/resumable sessions, allowlisted custom tools only
```

## Build & test

```bash
pnpm install && pnpm build:runtime
~/.cargo/bin/cargo test          # 23 tests
~/.cargo/bin/cargo build
cd apps/desktop/ui && nsh check  # NSH Rust app type/build check
```

## CLI

```bash
forge run [--workspace DIR] [options] <prompt>
  --read-only | --ask | --worktree | --verify L1..L5
  --resume SESSION_ID          # continue a persisted Pi session (history restored)
  --provider P --model M       # default: remembered model in ui-settings.json, else first available Pi model
forge team --plan plan.json [--max-agents N] [--resource KEY=CAP] [--verify L2] [--read-only|--ask]
forge verify [--workspace DIR] [--level L1..L5] [--changed PATH] [--no-cache]
forge runs | forge snapshot --json
forge knowledge add --kind fact --title T --content C | forge knowledge list
forge retro <run-id>           # deterministic retro -> candidate experiences
forge experience list [--status active] | approve <id> | reject <id>
forge audit [--workspace DIR] [--deep]   # readiness score + .agent/readiness.md
```

### Team plan (`plan.json`)

```json
{
  "tasks": [
    { "id": "contract", "objective": "Define the shared type", "write_scope": ["src/types.ts"] },
    { "id": "impl", "objective": "Use the type", "depends_on": ["contract"], "write_scope": ["src/service.ts"], "resources": ["heavy_build"] },
    { "id": "parallel-build", "objective": "Independent build-heavy task", "write_scope": ["src/other.ts"], "isolation": "worktree" }
  ]
}
```

The scheduler is event-driven: dependencies, file ownership (overlapping write scopes serialize; actual writes are also scope-checked in the tool gateway), resource capacities, longest-downstream priority, and blocked detection. Each task runs in its own Pi session; sessions are persisted under `$FORGE_DATA_DIR/sessions/<id>`.

Tasks default to the shared workspace. Set `"isolation": "worktree"` for independent build-heavy tasks: Forge creates a detached git worktree under `$FORGE_DATA_DIR/worktrees/...`, copies the main workspace's uncommitted state into a temporary base commit, runs the worker there (so e.g. Swift/Cargo builds get their own build directory and can run concurrently), then copies changed files back on success and removes the worktree. Because each isolated task has its own build directory, omit shared `heavy_build` resource requirements when you want such tasks to run in parallel. Non-git workspaces fall back to shared mode.

### Tools (all through Rust ToolGateway)

`read_file`, `list_files`, `search_code`, `write_file`, `edit_file` (blake3 `expected_hash` conflict guard + unified diff), `run_command` (program+args, no shell string, timeout 1–600s, output truncated, env filtered, denied in read-only mode), `get_project_info`.

### Verification

`.agent/project.toml` `[[commands]]` with capabilities `type-check | lint | targeted-test | test | integration-test | verify`; fallback Cargo.toml (`cargo check`, `cargo test`) / package.json (`npm run lint|typecheck|test`). L1–L5 plan selection, structured `Passed/Failed/Blocked/Inconclusive`, persisted results, and content-addressed cache keyed on plan + git HEAD/status/diff + config.

### Knowledge / Retro / Readiness / Self-evolution

- Project knowledge + scoped experiences in SQLite; active experiences and project facts are injected into run/team/chat system prompts, and injected experience ids are recorded per run (`evolution.applied` event).
- Retro derives candidate experiences from persisted tool calls/verification outcomes, dedups by title, bumps occurrences.
- Closed self-evolution loop: every CLI `run`/`team` and desktop chat/team run automatically calls `KnowledgeService::complete_evolution` on finish (also available manually via `forge evolve <run-id>`): auto-retro candidates, feed run outcome back into applied experiences (`+0.05` confidence on completed, `-0.15` on failed, deprecated at `<= 0.25`), and auto-promote repeated candidates (`occurrences >= 3` → `validated`, `>= 5` → `active`, invalidated experiences are never resurrected). Manual `forge experience approve/reject` remains available as override.
- Readiness audit writes 8-dimension score + `.agent/readiness.md` and stores measurements.

## v0.3 implementation additions

- **Typed state machine** (`forge-core::state_machine`): `TaskTransition` + `transition()` rejecting illegal jumps (e.g. Running → Succeeded without verification, Cancelling → Cancelled only), `TaskStatus::Cancelling`.
- **Progress / failure analysis** (`progress`): snapshot fingerprints, oscillation/repeated-failure/no-progress/excessive-cost detection, remediation mapping.
- **Metrics** (`metrics`): execution spans, wall-clock union across parallel agents (interval merge), duplicate read fingerprints.
- **Context Engine** (`context`): `ContextItem` + token budget, mandatory overflow error, relevance×confidence ranking, untrusted-reference framing, context manifest output.
- **Skill Registry** (`skills` + `resources/skills/*`): SKILL.md frontmatter + manifest.toml, phase selection, token caps; `forge skills list`; CLI run now assembles system prompt through assembled context instead of string concatenation.
- **Transactional state+event**: `runs` transition/insert and durable `events` row commit in one SQLite transaction.
- **Recovery entry**: `forge recover [--mark-paused]` detects interrupted runs and requires explicit human decision instead of auto-restarting.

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
- **Worktree Pool** `WorktreePool`: idle slot reuse with `git reset --hard <base>` + `git clean -fd`, capacity bound, tested.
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
- Per-task Verification DAG nodes: `forge team --verify-nodes L1..L5` expands write-task graphs with independent Verify nodes executed by VerificationEngine (not inside Pi sessions); tested graph expansion.
- Retention GC: `[retention] session_days/evaluation_days` in `<data>/config.toml`; `forge storage gc` removes only aged orphan session dirs and expired evaluation records (`--dry-run` supported, tested).
- NSH bridge: added `OpenProject`, `RecoverRun`, `ResumeRun` commands; UI run detail shows observability metrics summary; NSH check passes.

## Remote host and provider SDK

- Provider SDK (`forge-provider-sdk`): `DiscoveryProvider` / `VerificationProvider` / `ContextProvider` traits, built-in Cargo + npm verification/discovery providers and README/architecture context provider, `.agent/providers.toml` enable/disable; VerificationEngine fallback now uses the registry; CLI `forge providers list`.
- Remote Host (`forge-host`): token-authenticated HTTP/1.1 JSON host exposing `/health`, `/snapshot`, `/events?cursor=&limit=`, `POST /command` using `CommandEnvelope`/`CommandReceipt`; CLI `forge serve --listen 127.0.0.1:7878 --token T`; tested with real TCP requests (401 without token, 200 health, OpenProject dispatch, snapshot cursor).

## Usable NSH workbench

`apps/desktop/ui` is now an end-to-end workbench (no terminal needed): 打开项目 (native folder picker), task input box, 发送 starts a real Pi Agent run with streaming text/tool steps, 运行状态, per-run events/metrics, and run history with refresh. 项目/模型默认走 Pi 首可用模型，写工具在项目根目录内自动允许，受 ToolGateway 路径与哈希冲突保护。

## Status

Physical v0.3 crate layout is in place:

```
apps/cli, apps/desktop/ui (NSH)
crates/
  forge-domain       ids/models/state enums/planning/paths/errors, TaskGraph
  forge-protocol     JSON-RPC runtime + tool wire types, app DTOs
  forge-store        SQLite migrations, repositories, durable events, edit journal, snapshots
  forge-runtime      Pi child process, RPC client, Mock/Replay runtime
  forge-tools        ToolGateway, policies/approvals, scoped tools, SessionToolRouter
  forge-workspace    git worktrees + WorktreePool
  forge-verification VerificationEngine, cache + in-flight dedup
  forge-context      Context Engine + Skill Registry
  forge-knowledge    Knowledge/Experience/Retro/Readiness
  forge-project      project inventory/discovery
  forge-execution    DAG scheduler, Actor, state machine, progress, replanning
  forge-application  Forge facade/services, edit reconciliation
  forge-evaluation   benchmark fixture/variant runner
  forge-nsh          NSH DTO bridge (transactional snapshot + dispatch)
```

`~/.cargo/bin/cargo test`: 44 tests pass across all crates. `nsh check` / `cargo check --manifest-path apps/desktop/ui/Cargo.toml` passes.

Note: storage layer still uses `rusqlite` (not SQLx); the rest of the previous backlog is complete. `nsh test` headless runner still times out in this environment.


## UI development notes

- UI is TSX + `nsh-shadcn` (`apps/desktop/ui`), Rust bridge in `ext/ui-native`.
- Start dev host with the cached Cargo fork so builds reuse `~/.cargo/targets`:
  `cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$PATH" nsh run .`
- TSX edits hot-reload in place; do not restart the host for UI changes.
- Layered components: `src/store.ts` (composition root), `src/state/` (reactive slices), `src/lib/` (pure helpers), `src/ui/` (primitives/page layout/format), `src/api.ts`, `src/types.ts`, page shells in `src/components/` (`TopBar`, `Sidebar`, `RunsView`, `VerifyView`, `KnowledgeView`, `SettingsDialog.tsx`) and feature groups `src/components/{chat,inspector,settings,team}/`.
