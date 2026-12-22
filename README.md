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
PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" cargo test --workspace
PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" pnpm --filter @forge/pi-runtime test
cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" nsh check  # NSH Rust app type/build check
cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" nsh test   # desktop unit + headless UI tests (see apps/desktop/ui/README.md)
```

## CLI

```bash
forge run [--workspace DIR] [options] <prompt>
  --read-only | --ask | --worktree (LayerFS isolated export kept after run) | --verify L1..L5
  --context-mode               # expose ctx_* tools, index large output locally (see docs/CONTEXT_MODE.md)
  --resume SESSION_ID          # continue a persisted Pi session (history restored)
  --resume-run RUN_ID          # resume an interrupted run from its persisted checkpoint/lease
  --provider P --model M       # default: remembered model in ui-settings.json, else first available Pi model
  --agent ID                   # use a registered agent's instructions, model policy, skills and tools
  --conversation ID            # attach to a persisted conversation (history, images, new messages)
forge agent list|create --manifest FILE|inspect <id>|update <id> --manifest FILE|duplicate|activate|archive|revisions|run <id> ...
forge conversation create|list|show|send ...   # persistent messages + CAS attachments
forge attachment import <path>
forge codegraph context|impact|search|index ...  # local CodeGraph provider + project index
forge fabric capture|snapshots|show|diff|read|verify|staging-clean|gc ...   # CAS trees/snapshots/change sets
forge fabric layer fork|list|show|stat|read|write|replace-symbol-body|delete|diff|checkpoint|discard|materialize|context ...
forge manifest show <run-id>|list              # frozen execution manifest (agent/model/skills/tools/snapshot/policy)
forge observations collect <run-id>|analyze <run-id>|list   # deterministic execution observations
forge evaluate fixture <fixture-dir> --workspace DIR | prepare <fixture-dir> <dir> | compare <samples.json> ...
forge team list|create|inspect|update|instantiate|temporary|instances|add-member|remove-member|replace-member|save-template|recommend ...
forge team post|board|ask|answer|inbox|consume|handoff ...   # blackboard, durable mailbox, question resolver, handoffs
forge team --plan plan.json [--team TEAM_ID|--team-instance ID] [--max-agents N] [--resource KEY=CAP] [--verify L2] [--read-only|--ask] [--context-mode]
forge team --resume-run RUN_ID     # resume an interrupted team run (skips succeeded tasks, restores handoffs/contracts)
forge verify [--workspace DIR] [--level L1..L5] [--changed PATH] [--no-cache]
forge runs | forge snapshot --json
forge knowledge add --kind fact --title T --content C | forge knowledge list | forge knowledge effectiveness
forge inspect <run-id>         # metrics/span report incl. model timing, tokens, output breakdown, waste
forge run profile|critical-path|waste|tools|timeline <run-id> [--json]
forge run compare <baseline> <candidate> [--json]
forge retro <run-id>           # deterministic retro -> candidate experiences
forge experience list [--status active] | approve <id> | reject <id>
forge audit [--workspace DIR] [--deep]   # readiness score + .agent/readiness.md
forge recover [--data-dir DIR] [--mark-paused] [--workspace DIR] [--resume RUN_ID]
forge doctor [--workspace DIR]  # DB/Node/Pi entry/project preflight
```

### Team plan (`plan.json`)

```json
{
  "contracts": [
    { "id": "api", "owner": "contract", "version": "v1", "paths": ["src/types.ts"], "frozen": true, "consumers": ["impl"] }
  ],
  "tasks": [
    { "id": "contract", "objective": "Define the shared type", "write_scope": ["src/types.ts"], "acceptance": ["type compiles"] },
    { "id": "impl", "objective": "Use the type", "depends_on": ["contract"], "consumes": ["api"], "write_scope": ["src/service.ts"], "resources": ["heavy_build"] },
    { "id": "parallel-build", "objective": "Independent build-heavy task", "write_scope": ["src/other.ts"], "isolation": "layerfs", "affinity": "frontend" }
  ]
}
```

The scheduler is event-driven: dependencies (including implicit owner dependency for non-frozen contracts), file ownership (overlapping write scopes serialize; actual writes are also scope-checked in the tool gateway), resource capacities, weighted critical-path priority with affinity tie-break, plan performance lint warnings, and blocked detection. Team workers run in pooled persistent Pi sessions (`worker-N`) with a stable system prefix and a per-task layered ContextPack; successful shared tasks can reuse the worker session until its task/context budget, failure, or contract change resets it. Sessions are persisted under `$FORGE_DATA_DIR/sessions/<id>`.

Team isolation is unified on **LayerFS** (`isolation: "layerfs"`, the default; legacy `"worktree"` plans are routed through LayerFS; `"isolation": "shared"` remains an explicit opt-out). Forge imports the workspace once into a local LayerFS Store under `$FORGE_DATA_DIR/layerfs` (`LAYERFS_ROOT`), forks a Branch per task, mounts it as a host Workspace (loopback NFSv3 on macOS), commits the task's changes, merges into a per-run integration Branch, publishes to `main` and copies changed files back to the real workspace at the end. Conflicts fail the task with the conflicting paths (retry once with feedback). `.git` is hidden inside LayerFS projects because a live `.git` on the NFS mount stalls model requests and makes unmount busy on macOS; the real workspace keeps git. Prerequisite: build LayerFS v2.0.0 (`cargo build --locked -p layerfs-cli -p layerfs-daemon` in the layerfs repo) and put `layerfs` + `layerfs-daemon` on `PATH` or set `FORGE_LAYERFS_BIN`. `forge run --worktree` uses the same LayerFS project/branch flow and exports the branch to `$FORGE_DATA_DIR/layerfs/worktrees/<project>/<run>` (kept after the run).

### Tools (all through Rust ToolGateway)

`read_file` (500-line default chunks with `nextOffset`, capped at 16000 chars per chunk, duplicate-read dedup notice with `force` override), `inspect_file`, `read_files`, `read_ranges`, `query_json`, `get_file_outline`, `read_symbols`, `get_public_api`, `read_reference`, `codegraph_context` (symbol definition, signature, consumers, dependencies, tests and related symbols in one call), `codegraph_impact` (transitive affected files + tests), `engineering_context` (multi-symbol or file-based Engineering Graph context with shared token budget, metadata/freshness/limitations and missing-symbol reporting), `replace_symbol_body` (semantic body replacement with hash guard/scope/approval/journal), `list_files`, `search_code`, `write_file`, `edit_file` (blake3 `expected_hash` conflict guard + unified diff), `run_command` (program+args, no shell string, timeout 1–600s, output truncated, env filtered, denied in read-only mode, deterministic argument constraints, shared-cache mutation guard, resource leases, supervised process group + journal), `get_project_info`, `team_publish` / `team_inbox` (team-run notes on the per-run mailbox channel).

Team workers for `implement` tasks fail if they finish without any successful `write_file`/`edit_file` call, so a worker cannot claim success by only summarizing a plan. A worker's `submit_result` with `status: "blocked"` or `"failed"` also overrides a clean exit and marks the task `blocked`/`failed`. Identical failing commands are blocked after 3 failures until an edit resets the probe ledger; workers with no source edit after a configurable number of model requests are aborted.

Desktop Team mode (`apps/desktop/ui/ext/ui-native/src/team*.rs`) now matches the CLI on the core safety gates and plan features: per-task `agent` presets (instructions/skills/tools/model policy), `contracts`/`consumes` with implicit owner dependencies, acceptance criteria passed to workers, `implement` tasks with a write scope fail without a successful write/edit, `submit_result` blocked/failed overrides completion, failed tasks retry once with the failure reason (attempts recorded in `attempts`), `verifyNodes` runs shift-left verification inside each write task workspace before merge (skipped when no checks are discovered), start/end snapshots record `run.change_set` plus `dirtyAtStart`, and workers can share notes via `team_publish`/`team_inbox` (structured handoffs include changed files and contracts). Desktop reuses worker sessions through `WorkerPool` for same-agent/model shared tasks (stable system prompt + per-task dynamic context in the prompt); it still uses its own prompt/context path rather than the CLI ContextPack, contract registry readiness and preflight.

### Context Mode (opt-in, native)

Enable globally in 设置 → 通用 (`ui-settings.json` `contextMode`) or with `--context-mode` on `forge run` / `forge team` (CLI also falls back to the remembered `ui-settings.json` value). Extra tools `ctx_execute`, `ctx_batch`, `ctx_index`, `ctx_search`, `ctx_stats`, `ctx_purge` route through the same Rust `ToolGateway` and Pi tool bridge as every other tool, and large output/files/logs are indexed into a local per-workspace SQLite store (migration `0022_context_mode`) while only bounded previews or search hits return to the model. Full-file `read_file` over 16 KB is rejected with guidance in this mode and large `run_command` output is indexed automatically. Details, policy/approval behavior and limits: [`docs/CONTEXT_MODE.md`](docs/CONTEXT_MODE.md).

### Durable execution / restart recovery

Migration `0023_run_resume` adds `run_resume_state`, `run_checkpoints` and `run_leases`:

- Every `forge run` / `forge team` and desktop chat/team run persists a resume cursor (kind, phase, generation, session id, workspace root/snapshot, payload) plus append-only checkpoints at safe boundaries (session created, tool start/finish, task start/finish, agent completed, terminal status). Desktop team runs also persist a CLI-compatible plan and per-task handoffs so they can be resumed after an app restart.
- A cross-process lease with heartbeat and generation fencing prevents two workers from running the same run; a resumed worker bumps the generation so stale writers are rejected.
- `forge recover` lists interrupted runs with phase/generation/checkpoint count/lease info; `forge recover --resume <run-id>` (or `forge run|team --resume-run <run-id>`) reconciles unfinished edit intents and supervised processes, restores the stored workspace snapshot/session, and continues. Interrupted desktop runs can be resumed the same way from the CLI.
- Team resume rebuilds the plan graph from persisted task statuses: `succeeded`/`skipped` tasks are kept, interrupted/failed tasks reset to `pending`, contract readiness and per-task structured handoffs are reloaded, and completed tasks are not re-executed.
- Workers resolve the active Lab runtime bundle for `FORGE_RUNTIME_TARGET` (default `forge`) when starting, so a promoted bundle is picked up after restart without editing the installed runtime directory.

### Execution Engine 2.0

See `docs/EXECUTION_ENGINE.md` for the full PERF-001..058 implementation map, configuration reference (`docs/execution-engine.project.toml`), benchmark plan (`benchmarks/README.md`) and known limitations. Highlights:

- `forge-environment`: process supervisor + startup reconciliation, host/workspace resource coordinator with cross-process advisory locks (NSH test / Cargo target / simulator), read-only reference registry, project preflight and deterministic command validation.
- `forge-intelligence`: run fact store, contract registry, probe/progress tracking, verification diagnostics, structured handoffs, worker pool/session reuse, model router + throughput stats, output classification, variant scoring, build fingerprint and in-flight dedup.
- Verification: resource leases + supervised checks + check-level incremental cache + aggregated diagnostics; `forge inspect` and `forge run profile/critical-path/waste/tools/timeline/compare` expose model/tool/task performance and waste findings.

### Forge 2.0 (incremental, Batches 01–08 core)

See `docs/FORGE_2_0.md` for the chapter/batch implementation map, CLI reference, deviations and deferred work. Highlights:

- `forge-artifacts` + migrations `0012`–`0016`: BLAKE3 content-addressed object store (`objects/b3/...`, staging + atomic publish, metadata + references), attachments with text/image/JSON processors.
- Agents as first-class versioned objects (`forge agent ...`, manifest TOML + `instructions.md`), built-in agents (`builtin:general`, `implementer`, `reviewer`, `rust-engineer`, `nsh-engineer`, `ui-designer`), and Agent → Pi Session wiring in `forge run --agent` / `forge team --team`.
- Conversations + messages + attachments (`forge conversation ...`), `forge run --agent --conversation` persists both turns and forwards trailing-turn images through `prompt_with_images`.
- Team templates/instances/agent instances + dynamic membership/replacement/handoff (`forge team ...`), deterministic capability-based team selection (`forge team recommend`, incremental set-cover + bounded exhaustive search), durable mailbox/blackboard/question resolver (`forge team ask|answer|inbox|post|board`).
- Local CodeGraph provider + `codegraph_context` / `codegraph_impact` tools and `forge codegraph` CLI.
- Pluggable workspace backends (`Shared`, `NativeClone` APFS CoW with copy fallback, `GitWorktree`) with manifest snapshots and contract tests in `forge-workspace`.
- Custom model providers: Forge owns `<data_dir>/pi/models.json` + `auth.json` (auto-migrates legacy `~/.pi/agent` on first use, moving literal keys into private `auth.json`); 设置 → 模型与供应商 supports add/edit/delete providers, model lists, API keys and merge-import of legacy config; provider config is shared by UI and CLI/Pi runtime (`PI_CODING_AGENT_DIR`).

### Forge Advanced Architecture (Round 1 foundation)

See `docs/FORGE_ADVANCED.md` for the full mapping. Implemented this round:

- **Fabric storage**: `forge-artifacts::ObjectStore` — deterministic tree objects, project snapshots captured from the effective working tree (dirty + untracked preserved), incremental capture, snapshot diff, integrity verification, staging cleanup, CAS references and mark-and-sweep GC. Migration `0017`.
- **Engineering Graph**: `EngineeringGraphService` over the local CodeGraph provider (stable symbol keys, freshness/providers/limitations metadata, multi-symbol context with shared budget) and the `engineering_context` tool.
- **Execution manifest & observations**: frozen `ExecutionManifest` persisted per `forge run`/`forge team` (agent revision, model, skills, tools, providers, project snapshot, policy fingerprint, Pi SDK version — unavailable fields explicitly listed); deterministic observation detectors + idempotent observation store.
- **Independent evaluation**: isolated fixture source/evaluator (`benchmarks/fixtures/foundation/` six deterministic fixtures), execution success separate from acceptance, paired comparison and promotion gate; CLI `forge evaluate ...`.
- **workspace layers, materialization & overlay**: `VirtualWorkspace` copy-on-write layers with revision CAS and atomic transactions, incremental `Materializer`/slot pool, `GraphOverlay` with public API fingerprints and consumer invalidation, semantic `replace_symbol_body` tool; Sanguo snapshot/layer/materialization experiment recorded in `docs/ADVANCED_COMPLETION_PLAN.md`.
- `forge run` / `forge team` now capture a start snapshot, record the manifest, emit a `run.change_set` event with the end snapshot diff, and collect observations automatically.
- **Evolution Engine**: migrations `0019`/`0025` (opportunities, proposals, experiments, samples, active revision pointers, promotions with evidence/override snapshot); `forge evolution scan|auto|draft-inputs|effectiveness|propose-agent|propose-team|propose-knowledge|propose-skill|propose-config|experiment|promote|rollback|active|active-config|promotions`. Agent/Team candidates reuse inactive revisions; Knowledge activates experiences; Skill writes an overlay under `<data_dir>/skills` with history/rollback; generic config targets persist revision files with `active_config` (`context_policy/global` drives prompt context budget); promotion requires evaluated experiment evidence or an explicit `--force --reason` override; effect is measured before/after via `effectiveness`; the auto cycle accepts LLM/rule `ProposalDraft`s (desktop 模型提炼 toggle) and `send_to_lab` forks proposals into Lab candidates. See `docs/EVOLUTION.md`.
- **Action Graph / test impact (B08)**: `forge actions plan|impact|run` maps changed paths to declared test targets (explicit mapping → compiler/build manifest → codegraph references → naming conventions; unknown mapping expands to all targets), fingerprints actions by snapshot + env + args, executes in dependency order with persistent `verification_cache` caching, and invalidates evidence on snapshot/API/key changes.
- **Forge Lab**: migrations `0020` (lab candidates, runtime bundles); `forge lab candidate create|write|materialize|build|show`, `forge lab bundle create`, `forge lab promote|rollback|active` (explicit approval, pointer switch), and `forge lab harness` with `SubjectRuntime` implementations (`CommandSubject`, `InstalledForgeSubject`, `CandidateForgeSubject`, `MockSubject`, `ReplaySubject`) scored by the independent evaluator; macOS Seatbelt sandbox by default (strict read/write roots, `--no-sandbox` opt-out, `forge doctor` preflight) and host Pi-runtime fallback for runtime bundles.
- **NSH workspaces**: `ui-native` routes `/fabric/*`, `/graph/search`, `/graph/context`, `/graph/impact`, `/evolution/*`, `/lab/*` and sidebar sections 工程 / 进化 / 实验室 with Workspaces (layer create/diff/file staging/materialize), Code Graph (symbol browser/search, definition/consumers/tests/dependencies detail, impact analysis and in-app file review), Evolution Center (scan, approve/reject, rollback) and Lab (candidates, approval-gated releases) screens.

### Verification

`.agent/project.toml` `[[commands]]` with capabilities `type-check | lint | targeted-test | test | integration-test | verify`; fallback Cargo.toml (`cargo check`, `cargo test`) / package.json (`npm run lint|typecheck|test`). L1–L5 plan selection, structured `Passed/Failed/Blocked/Inconclusive`, persisted results, and content-addressed cache keyed on plan + git HEAD/status/diff + config.

### Knowledge / Retro / Readiness / Self-evolution

- Project knowledge + scoped experiences in SQLite; active experiences and project facts are injected into run/team/chat system prompts, and injected experience ids are recorded per run (`evolution.applied` event).
- **项目记忆（Memory Center）**：侧栏「记忆」页统一展示三层记忆——仓库规则（`AGENTS.md`/`CLAUDE.md`/`.agent/memory.md`，只读；超长 memory 注入索引摘要 + 最近条目全文，旧条目按需 read_file/@ 读取）、项目知识（`knowledge_items`：增删改/启停/项目↔全局/同标题去重 + 注入/引用计数）、自动经验（学习状态与注入策略解耦：`auto/pinned/muted` 或中文状态、置信度、注入/引用次数、启停、一键沉淀为进化中心候选）；注入按任务 query + agent/skills facets 排序去重并带 `[memory #id]`，`memory_search`/`memory_get` 工具可按需检索剩余记忆并记 `memory.cited`；记录 `context.manifest` 事件并在页面展示最近一次注入的预算、入选与被丢弃条目；「整理记忆」由确定性编译器或离线模型园丁把启用经验合并压缩成分节的**记忆手册 Playbook**，作为 `playbook` 候选走进化中心审批/回滚（迁移 0027 `memory_playbooks`）。详见 `docs/MEMORY.md`。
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
- Shift-left per-task verification: `forge team --verify-nodes L1..L5` runs VerificationEngine inside each write task workspace before commit/merge/finalize (skipped when no checks are discovered); graph expansion helper `expand_with_verification` remains tested in `forge-execution`.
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
  forge-workspace    LayerFS team workspace backend (branches/mount/merge/publish/copy-back) + WorkspaceBackend seam (shared / native-clone / git-worktree / layerfs)
  forge-verification VerificationEngine, cache + in-flight dedup
  forge-context      Context Engine + Skill Registry + layered ContextPack
  forge-knowledge    Knowledge/Experience/Retro/Readiness/Effectiveness
  forge-project      project inventory/discovery
  forge-execution    DAG scheduler, Actor, state machine, progress, replanning
  forge-environment  process supervisor/journal, resource coordinator, references, preflight
  forge-intelligence facts, contracts, probes/progress, diagnostics, handoff, worker pool, model router, build fingerprint
  forge-artifacts    BLAKE3 content-addressed artifact store (objects/b3, metadata/refs, attachment processors in application)
  forge-codegraph    local CodeGraph provider + impact analysis
  forge-application  Forge facade/services (agents, conversations, teams, collaboration, edit reconciliation)
  forge-evaluation   benchmark fixture/variant runner
  forge-observability spans/analytics/waste/profile/compare
  forge-provider-sdk discovery/verification/context providers
  forge-host         token-authenticated HTTP host
  forge-nsh          NSH DTO bridge (transactional snapshot + dispatch)
```

Run `cargo test --workspace`, `pnpm --filter @forge/pi-runtime test`, `nsh check` and `nsh test` for the current test totals; all pass in this environment (see `docs/FORGE_2_0.md` and `docs/EXECUTION_ENGINE.md`). `nsh test` runs `ext/ui-native` cargo tests plus the NSH test files under `apps/desktop/ui` (`App.test.tsx`, `tests/unit/*.test.ts`, `tests/ui/*.test.tsx`, ~30s on a cold headless build and ~2-3s warm).

Note: storage layer still uses `rusqlite` (not SQLx); UUIDs are v4 string IDs. Some Forge 2.0 batches are deferred or partial — see `docs/FORGE_2_0.md`. `nsh test` headless runner was previously noted as timing out in this environment; it was re-verified on 2026-12-22 and now runs reliably.


## UI development notes

- UI is TSX + `nsh-shadcn` (`apps/desktop/ui`), Rust bridge in `ext/ui-native`.
- Start dev host with the cached Cargo fork so builds reuse `~/.cargo/targets`:
  `cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$PATH" nsh run .`
- TSX edits hot-reload in place; Rust edits rebuild while the app keeps running and are applied in place. Do not restart the host for code changes: `scripts/restart-ui.sh` only triggers an in-place rebuild when a host is alive and launches one when it is not.
- Layered components: `src/store.ts` (composition root), `src/state/` (reactive slices), `src/lib/` (pure helpers), `src/ui/` (primitives/page layout/format), `src/api.ts`, `src/types.ts`, page shells in `src/components/` (`TopBar`, `Sidebar`, `RunsView`, `VerifyView`, `KnowledgeView`, `SettingsDialog.tsx`) and feature groups `src/components/{chat,inspector,settings,team}/`.
