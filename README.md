# Forge

Local-first software engineering agent platform: an NSH desktop workbench and a CLI on top of a shared Rust core, with Pi running the model loop in a managed Node.js child process.

- [Development guide](AGENTS.md) — change workflow, module entry points, verification commands
- [Architecture overview](docs/ARCHITECTURE.md) — services, execution path and extension points
- [Documentation index](#documentation)

## Architecture

```
NSH Desktop (apps/desktop/ui, Rust)     CLI (apps/cli)
        │                                    │
        └──────────────┬─────────────────────┘
                       ▼
Rust Core (forge-application / forge-domain / forge-store / forge-runtime / forge-protocol)
  Adaptive tools, SQLite persistence, verification cache, task graph + scheduler,
  file ownership leases, resource pools, knowledge/experiences, retro, readiness audit
                       │ NDJSON JSON-RPC 2.0 over stdio
Pi Runtime (runtime/pi, @mariozechner/pi-coding-agent 0.73.1)
  multi-session, persistent/resumable sessions, allowlisted custom tools only
```

Rust owns execution policy and durable state; the desktop and CLI compose the same Rust services and share the SQLite store (`$FORGE_DATA_DIR`, default `~/.forge`). See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the service map and extension points.

## Build & test

Prerequisites: Rust toolchain, Node.js + pnpm, and NSH for the desktop app.

```bash
pnpm install --frozen-lockfile
scripts/agent-test.sh run runtime  # build Pi, then run its Node tests
scripts/agent-test.sh run rust     # Cargo workspace including the CLI
scripts/agent-test.sh run ui       # macOS with NSH installed, includes ui-native
```

`scripts/agent-test.sh affected HEAD` suggests the scopes affected by the working tree; `--force` bypasses the success cache. Individual commands: `cargo test --workspace`, `pnpm --filter @forge/pi-runtime test`, `nsh check`, `nsh test`.

## CI and packaging

GitHub Actions runs on pushes to `master`/`main`, pull requests and `v*` tags:

- `CI` ([.github/workflows/ci.yml](.github/workflows/ci.yml)): Rust workspace `cargo check` + `cargo test` on Linux, Pi runtime build + tests, and `nsh check` + `nsh test` on macOS (NSH installed via `https://nsh.dev/install.sh`).
- `Package` ([.github/workflows/package.yml](.github/workflows/package.yml)): builds CLI bundles for Linux and macOS (`forge` binary + production `runtime/pi` + `resources`), packages the macOS desktop app (`nsh package --target macos`) with `runtime/pi` and `resources` beside the `.app`, and uploads both as workflow artifacts. Pushing a `v*` tag also publishes a GitHub Release with the archives.

Packaged bundles find `runtime/pi` and `resources` next to the executable (or via `FORGE_RUNTIME_DIR` / `FORGE_RESOURCES_DIR`) and still require Node.js on `PATH`.

## Desktop

`apps/desktop/ui` is an end-to-end workbench (no terminal required): open a project with the native folder picker, describe a task, and watch a real Pi agent run with streaming text/tool steps, approval prompts, run events, metrics and history. Navigation covers 对话 / 团队 plus 工程 (Git / 验证 / 代码图); skills, memory, evolution, lab and virtual-layer views live in Settings.

UI development notes:

- TSX + `nsh-shadcn`, Rust bridge in `apps/desktop/ui/ext/ui-native`.
- Start the dev host with the cached Cargo fork so builds reuse `~/.cargo/targets`:
  `cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$PATH" nsh run .`
- TSX edits hot-reload in place; Rust edits rebuild while the app keeps running and are applied in place. Do not restart the host for code changes: `scripts/restart-ui.sh` triggers an in-place rebuild when a host is alive and launches one when it is not.
- Layered components: `src/store.ts` (composition root), `src/state/` (reactive slices), `src/lib/` (pure helpers), `src/ui/` (primitives/page layout/format), `src/api.ts`, `src/types.ts`, page shells in `src/components/` (`TopBar`, `Sidebar`, `RunsView`, `VerifyView`, `KnowledgeView`, `SettingsDialog.tsx`) and feature groups `src/components/{chat,inspector,settings,team}/`.
- See [apps/desktop/ui/README.md](apps/desktop/ui/README.md), [docs/UI_SPEC.md](docs/UI_SPEC.md) and [docs/NSH_UI.md](docs/NSH_UI.md).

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

## Capabilities

### Tools

All tool calls go through the Rust `ToolGateway` with path confinement, approval policy, write scopes, hash guards and an audit trail:

`read_file` (500-line default chunks with `nextOffset`, capped at 16000 chars per chunk, duplicate-read dedup notice with `force` override), `inspect_file`, `read_files`, `read_ranges`, `query_json`, `get_file_outline`, `read_symbols`, `get_public_api`, `read_reference`, `codegraph_context` (symbol definition, signature, consumers, dependencies, tests and related symbols in one call), `codegraph_impact` (transitive affected files + tests), `engineering_context` (multi-symbol or file-based Engineering Graph context with shared token budget, metadata/freshness/limitations and missing-symbol reporting), `replace_symbol_body` (semantic body replacement with hash guard/scope/approval/journal), `list_files`, `search_code`, `write_file`, `edit_file` (blake3 `expected_hash` conflict guard + unified diff), `run_command` (program+args, no shell string, timeout 1–600s, output truncated, env filtered, denied in read-only mode, deterministic argument constraints, shared-cache mutation guard, resource leases, supervised process group + journal), `get_project_info`, `team_publish` / `team_inbox` (team-run notes on the per-run mailbox channel).

Team safety gates: workers for `implement` tasks fail if they finish without any successful `write_file`/`edit_file` call, so a worker cannot claim success by only summarizing a plan. A worker's `submit_result` with `status: "blocked"` or `"failed"` overrides a clean exit and marks the task `blocked`/`failed`. Identical failing commands are blocked after 3 failures until an edit resets the probe ledger; workers with no source edit after a configurable number of model requests are aborted.

### Context Mode (opt-in)

Enable globally in 设置 → 通用 (`ui-settings.json` `contextMode`) or with `--context-mode` on `forge run` / `forge team` (CLI also falls back to the remembered `ui-settings.json` value). Extra tools `ctx_execute`, `ctx_batch`, `ctx_index`, `ctx_search`, `ctx_stats`, `ctx_purge` route through the same Rust `ToolGateway` and Pi tool bridge as every other tool, and large output/files/logs are indexed into a local per-workspace SQLite store (migration `0022_context_mode`) while only bounded previews or search hits return to the model. Full-file `read_file` over 16 KB is rejected with guidance in this mode and large `run_command` output is indexed automatically. See [docs/CONTEXT_MODE.md](docs/CONTEXT_MODE.md).

### Durable execution and restart recovery

Migration `0023_run_resume` adds `run_resume_state`, `run_checkpoints` and `run_leases`:

- Every `forge run` / `forge team` and desktop chat/team run persists a resume cursor (kind, phase, generation, session id, workspace root/snapshot, payload) plus append-only checkpoints at safe boundaries (session created, tool start/finish, task start/finish, agent completed, terminal status). Desktop team runs also persist a CLI-compatible plan and per-task handoffs so they can be resumed after an app restart.
- A cross-process lease with heartbeat and generation fencing prevents two workers from running the same run; a resumed worker bumps the generation so stale writers are rejected.
- `forge recover` lists interrupted runs with phase/generation/checkpoint count/lease info; `forge recover --resume <run-id>` (or `forge run|team --resume-run <run-id>`) reconciles unfinished edit intents and supervised processes, restores the stored workspace snapshot/session, and continues. Interrupted desktop runs can be resumed the same way from the CLI.
- Team resume rebuilds the plan graph from persisted task statuses: `succeeded`/`skipped` tasks are kept, interrupted/failed tasks reset to `pending`, contract readiness and per-task structured handoffs are reloaded, and completed tasks are not re-executed.
- Workers resolve the active Lab runtime bundle for `FORGE_RUNTIME_TARGET` (default `forge`) when starting, so a promoted bundle is picked up after restart without editing the installed runtime directory.

### Verification and execution engine

- `.agent/project.toml` `[[commands]]` with capabilities `type-check | lint | targeted-test | test | integration-test | verify`; fallback Cargo.toml (`cargo check`, `cargo test`) / package.json (`npm run lint|typecheck|test`). L1–L5 plan selection, structured `Passed/Failed/Blocked/Inconclusive`, persisted results, and content-addressed cache keyed on plan + git HEAD/status/diff + config.
- `forge-environment`: process supervisor + startup reconciliation, host/workspace resource coordinator with cross-process advisory locks (NSH test / Cargo target / simulator), read-only reference registry, project preflight and deterministic command validation.
- `forge-intelligence`: run fact store, contract registry, probe/progress tracking, verification diagnostics, structured handoffs, worker pool/session reuse, model router + throughput stats, output classification, variant scoring, build fingerprint and in-flight dedup.
- Verification: resource leases + supervised checks + check-level incremental cache + aggregated diagnostics; `forge inspect` and `forge run profile/critical-path/waste/tools/timeline/compare` expose model/tool/task performance and waste findings.
- See [docs/EXECUTION_ENGINE.md](docs/EXECUTION_ENGINE.md) for the PERF-001..058 map, configuration reference (`docs/execution-engine.project.toml`), benchmark plan ([benchmarks/README.md](benchmarks/README.md)) and known limitations.

### Memory, knowledge and self-evolution

- Project knowledge + scoped experiences in SQLite; active experiences and project facts are injected into run/team/chat system prompts, and injected experience ids are recorded per run (`evolution.applied` event).
- **Memory Center** (侧栏「记忆」): three layers in one view — repository rules (`AGENTS.md` / `CLAUDE.md` / `.agent/memory.md`, read-only; long memory injects an index summary plus recent entries), project knowledge (`knowledge_items`, CRUD/enable/disable/project↔global/dedupe + injection and citation counts), and automatic experiences (learning state decoupled from injection policy, confidence, citation counts, promote to Evolution Center candidate). Injection ranks by task query + agent/skills facets with `[memory #id]`; `memory_search`/`memory_get` retrieve remaining memories on demand (`memory.cited`); `context.manifest` events show the latest injection budget/selected/dropped entries; 「整理记忆」 compiles enabled experiences into a Playbook candidate for Evolution Center approval/rollback (migration `0027`). See [docs/MEMORY.md](docs/MEMORY.md).
- Closed self-evolution loop: every CLI `run`/`team` and desktop chat/team run calls `KnowledgeService::complete_evolution` on finish (also `forge evolve <run-id>`): auto-retro candidates, feed run outcome back into applied experiences (`+0.05` confidence on completed, `-0.15` on failed, deprecated at `<= 0.25`), and auto-promote repeated candidates (`occurrences >= 3` → `validated`, `>= 5` → `active`, invalidated experiences are never resurrected). Manual `forge experience approve/reject` remains available as override.
- Retro derives candidate experiences from persisted tool calls/verification outcomes, dedups by title, bumps occurrences.
- Readiness audit writes an 8-dimension score + `.agent/readiness.md` and stores measurements.
- **Evolution Engine**: migrations `0019`/`0025` (opportunities, proposals, experiments, samples, active revision pointers, promotions with evidence/override snapshot); `forge evolution scan|auto|draft-inputs|effectiveness|propose-agent|propose-team|propose-knowledge|propose-skill|propose-config|experiment|promote|rollback|active|active-config|promotions`. Agent/Team candidates reuse inactive revisions; Knowledge activates experiences; Skill writes an overlay under `<data_dir>/skills` with history/rollback; generic config targets persist revision files with `active_config` (`context_policy/global` drives prompt context budget); promotion requires evaluated experiment evidence or an explicit `--force --reason` override; effect is measured before/after via `effectiveness`; the auto cycle accepts LLM/rule `ProposalDraft`s (desktop 模型提炼 toggle) and `send_to_lab` forks proposals into Lab candidates. See [docs/EVOLUTION.md](docs/EVOLUTION.md).

### Fabric, CodeGraph, agents and Lab

- **Fabric storage**: `forge-artifacts::ObjectStore` — deterministic tree objects, project snapshots captured from the effective working tree (dirty + untracked preserved), incremental capture, snapshot diff, integrity verification, staging cleanup, CAS references and mark-and-sweep GC (migration `0017`).
- **Engineering Graph**: `EngineeringGraphService` over the local CodeGraph provider (stable symbol keys, freshness/providers/limitations metadata, multi-symbol context with shared budget) and the `engineering_context` tool; `codegraph_context` / `codegraph_impact` tools and `forge codegraph` CLI.
- **Execution manifest & observations**: frozen `ExecutionManifest` persisted per `forge run`/`forge team` (agent revision, model, skills, tools, providers, project snapshot, policy fingerprint, Pi SDK version — unavailable fields explicitly listed); deterministic observation detectors + idempotent observation store. `forge run` / `forge team` capture a start snapshot, emit a `run.change_set` event with the end snapshot diff, and collect observations automatically.
- **Independent evaluation**: isolated fixture source/evaluator (`benchmarks/fixtures/foundation/` six deterministic fixtures), execution success separate from acceptance, paired comparison and promotion gate; CLI `forge evaluate ...`.
- **Workspace layers, materialization & overlay**: `VirtualWorkspace` copy-on-write layers with revision CAS and atomic transactions, incremental `Materializer`/slot pool, `GraphOverlay` with public API fingerprints and consumer invalidation, semantic `replace_symbol_body` tool.
- **Action Graph / test impact**: `forge actions plan|impact|run` maps changed paths to declared test targets (explicit mapping → compiler/build manifest → codegraph references → naming conventions; unknown mapping expands to all targets), fingerprints actions by snapshot + env + args, executes in dependency order with persistent `verification_cache` caching, and invalidates evidence on snapshot/API/key changes.
- **Forge Lab**: migrations `0020` (lab candidates, runtime bundles); `forge lab candidate create|write|materialize|build|show`, `forge lab bundle create`, `forge lab promote|rollback|active` (explicit approval, pointer switch), and `forge lab harness` with `SubjectRuntime` implementations (`CommandSubject`, `InstalledForgeSubject`, `CandidateForgeSubject`, `MockSubject`, `ReplaySubject`) scored by the independent evaluator; macOS Seatbelt sandbox by default (strict read/write roots, `--no-sandbox` opt-out, `forge doctor` preflight) and host Pi-runtime fallback for runtime bundles.
- **Agents & conversations**: agents as first-class versioned objects (`forge agent ...`, manifest TOML + `instructions.md`), built-in agents (`builtin:general`, `implementer`, `reviewer`, `rust-engineer`, `nsh-engineer`, `ui-designer`), Agent → Pi Session wiring in `forge run --agent` / `forge team --team`; conversations + messages + attachments (`forge conversation ...`), `forge run --agent --conversation` persists both turns and forwards trailing-turn images through `prompt_with_images`.
- **Team templates & collaboration**: templates/instances/agent instances + dynamic membership/replacement/handoff, deterministic capability-based team selection (`forge team recommend`, incremental set-cover + bounded exhaustive search), durable mailbox/blackboard/question resolver (`forge team ask|answer|inbox|post|board`).
- **Pluggable workspace backends**: `Shared`, `NativeClone` (APFS CoW with copy fallback), `GitWorktree`, unified behind LayerFS for team runs.
- **Custom model providers**: Forge owns `<data_dir>/pi/models.json` + `auth.json` (auto-migrates legacy `~/.pi/agent` on first use, moving literal keys into private `auth.json`); 设置 → 模型与供应商 supports add/edit/delete providers, model lists, API keys and merge-import of legacy config; provider config is shared by UI and CLI/Pi runtime (`PI_CODING_AGENT_DIR`).
- **NSH workspaces**: `ui-native` routes `/fabric/*`, `/graph/search`, `/graph/context`, `/graph/impact`, `/evolution/*`, `/lab/*` and sidebar sections 工程 / 进化 / 实验室 with Workspaces (layer create/diff/file staging/materialize), Code Graph (symbol browser/search, definition/consumers/tests/dependencies detail, impact analysis and in-app file review), Evolution Center (scan, approve/reject, rollback) and Lab (candidates, approval-gated releases) screens.
- See [docs/FORGE_2_0.md](docs/FORGE_2_0.md), [docs/FORGE_ADVANCED.md](docs/FORGE_ADVANCED.md), [docs/ADVANCED_COMPLETION_PLAN.md](docs/ADVANCED_COMPLETION_PLAN.md) and [docs/EXECUTION_ENGINE.md](docs/EXECUTION_ENGINE.md).

### Remote host, providers and MCP

- Provider SDK (`forge-provider-sdk`): `DiscoveryProvider` / `VerificationProvider` / `ContextProvider` traits, built-in Cargo + npm verification/discovery providers and README/architecture context provider, `.agent/providers.toml` enable/disable; VerificationEngine fallback uses the registry; CLI `forge providers list`.
- Remote Host (`forge-host`): token-authenticated HTTP/1.1 JSON host exposing `/health`, `/snapshot`, `/events?cursor=&limit=`, `POST /command` using `CommandEnvelope`/`CommandReceipt`; CLI `forge serve --listen 127.0.0.1:7878 --token T`.
- MCP client: stdio MCP servers configured via project/global JSON; see [docs/MCP.md](docs/MCP.md).

## Project layout

```
apps/cli, apps/desktop/ui (NSH)      runtime/pi (Pi SDK adapter)      migrations/ (SQLite)
crates/
  forge-domain       ids/models/state enums/planning/paths/errors, TaskGraph
  forge-protocol     JSON-RPC runtime + tool wire types, app DTOs
  forge-store        SQLite migrations, repositories, durable events, edit journal, snapshots
  forge-runtime      Pi child process, RPC client, Mock/Replay runtime
  forge-tools        ToolGateway, policies/approvals, scoped tools, SessionToolRouter
  forge-workspace    LayerFS team workspace backend (branches/mount/merge/publish/copy-back) + WorkspaceBackend seam (layerfs / native-clone / shared)
  forge-verification VerificationEngine, cache + in-flight dedup
  forge-context      Context Engine + Skill Registry + layered ContextPack
  forge-knowledge    Knowledge/Experience/Retro/Readiness/Effectiveness
  forge-project      project inventory/discovery
  forge-execution    DAG scheduler, Actor, state machine, progress, replanning
  forge-mission      mission decisions and scheduling
  forge-mission-runner mission plan execution with isolation, verification and review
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

Also: `resources/` (skills, profiles, policies, file-icons), `benchmarks/` (fixtures + benchmark plan), `docs/` (design records and specs), `scripts/` (`agent-test.sh`, `restart-ui.sh`).

## Documentation

| Document | Contents |
|---|---|
| [AGENTS.md](AGENTS.md) | Development workflow, module entry points, verification commands |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Service map, runtime/tools, state and execution |
| [docs/NSH_UI.md](docs/NSH_UI.md) · [docs/UI_SPEC.md](docs/UI_SPEC.md) | Desktop contract and UI spec |
| [docs/RUNTIME_PROTOCOL.md](docs/RUNTIME_PROTOCOL.md) | NDJSON JSON-RPC protocol between Rust and Pi |
| [docs/FORGE_2_0.md](docs/FORGE_2_0.md) | Forge 2.0 batch map, deviations, deferred work |
| [docs/FORGE_ADVANCED.md](docs/FORGE_ADVANCED.md) · [docs/ADVANCED_COMPLETION_PLAN.md](docs/ADVANCED_COMPLETION_PLAN.md) | Fabric, Evolution, Lab, Engineering Graph |
| [docs/EXECUTION_ENGINE.md](docs/EXECUTION_ENGINE.md) | Execution Engine 2.0 (PERF-001..058), benchmarks, limits |
| [docs/CONTEXT_MODE.md](docs/CONTEXT_MODE.md) | Native Context Mode tools, policy and limits |
| [docs/MEMORY.md](docs/MEMORY.md) | Memory Center: repository rules, knowledge, experiences, Playbook |
| [docs/EVOLUTION.md](docs/EVOLUTION.md) | Evolution Center data flow, proposals, experiments, rollback |
| [docs/MCP.md](docs/MCP.md) | MCP server configuration |
| [docs/IMPLEMENTATION_HISTORY.md](docs/IMPLEMENTATION_HISTORY.md) | Chronological implementation notes moved from the README |
| [docs/decisions/](docs/decisions/) | Architecture decision records |
| [benchmarks/README.md](benchmarks/README.md) | Benchmark fixtures and variants |
| [apps/desktop/ui/README.md](apps/desktop/ui/README.md) | Desktop UI development notes |

## Status and known limitations

- Storage uses `rusqlite` (not SQLx); UUIDs are v4 string IDs.
- Some Forge 2.0 batches are deferred or partial — see [docs/FORGE_2_0.md](docs/FORGE_2_0.md).
- Desktop Team mode matches the CLI on core safety gates and plan features but still uses its own prompt/context path rather than the CLI ContextPack, contract registry readiness and preflight.
- LayerFS team isolation requires `layerfs` + `layerfs-daemon` on `PATH` or `FORGE_LAYERFS_BIN`.
- `nsh test` runs `ext/ui-native` cargo tests plus the NSH test files under `apps/desktop/ui` (`App.test.tsx`, `tests/unit/*.test.ts`, `tests/ui/*.test.tsx`), ~30s cold / ~2–3s warm.
