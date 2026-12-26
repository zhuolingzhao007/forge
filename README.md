# Forge

Local-first software engineering agent platform: an NSH desktop workbench and a CLI on top of a shared Rust core, with Pi running the model loop in a managed Node.js child process.

- Rust owns execution policy, tool execution and durable state (SQLite via `rusqlite`).
- The desktop app and the CLI compose the same Rust services (`forge-application`).
- Pi (`runtime/pi`, `@mariozechner/pi-coding-agent` 0.73.1) runs model calls and the agent loop in a managed Node.js child process, speaking NDJSON JSON-RPC 2.0 over stdio.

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

Desktop and CLI share the same SQLite store (`$FORGE_DATA_DIR`, default `~/.forge`). Tool calls go through the Rust `ToolGateway` with path confinement, approval policy, write scopes, hash guards and an audit trail.

## Build & test

Prerequisites: Rust toolchain, Node.js 24 + pnpm 10, and NSH for the desktop app (`curl -fsSL https://nsh.dev/install.sh | sh`, version `0.10.1`).

```bash
pnpm install --frozen-lockfile
pnpm build:runtime                     # build runtime/pi/dist/main.js
cargo test --workspace                 # Rust core + CLI
pnpm --filter @forge/pi-runtime test   # Pi runtime Node tests
cd apps/desktop/ui && nsh check && nsh test   # desktop UI (macOS)
```

`scripts/agent-test.sh run <rust|ui|runtime|full>` wraps the same scopes with a result cache; it requires a local `.claude/agent-test.conf` (not tracked).

## CI and packaging

GitHub Actions runs on pushes to `master`/`main`, pull requests and `v*` tags:

- `CI` ([.github/workflows/ci.yml](.github/workflows/ci.yml)): Rust workspace `cargo check` + `cargo test` on Linux, Pi runtime build + tests, and `nsh check` + `nsh test` on macOS (NSH `0.10.1`).
- `Package` ([.github/workflows/package.yml](.github/workflows/package.yml)): runs on `v*` tags and manual `workflow_dispatch` (not on every push, to avoid contending with CI for macOS runners). Builds CLI bundles for Linux and macOS (`forge` binary + production `runtime/pi` + `resources`), packages the macOS desktop app (`nsh package --target macos`) with `runtime/pi` and `resources` beside the `.app`, and uploads them as workflow artifacts. Pushing a `v*` tag also publishes a GitHub Release with the archives.

Packaged bundles find `runtime/pi` and `resources` next to the executable (or via `FORGE_RUNTIME_DIR` / `FORGE_RESOURCES_DIR`) and still require Node.js on `PATH`.

## Desktop

`apps/desktop/ui` is an end-to-end workbench (no terminal required): open a project with the native folder picker, describe a task, and watch a real Pi agent run with streaming text/tool steps, approval prompts, run events, metrics and history. Navigation covers 对话 / 团队 plus 工程 (Git / 验证 / 代码图); skills, memory, evolution, lab and virtual-layer views live in Settings.

UI development notes:

- TSX + `nsh-shadcn`, Rust bridge in `apps/desktop/ui/ext/ui-native`.
- Start the dev host with the cached Cargo fork so builds reuse `~/.cargo/targets`:
  `cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$PATH" nsh run .`
- TSX edits hot-reload in place; Rust edits rebuild while the app keeps running and are applied in place. Do not restart the host for code changes: `scripts/restart-ui.sh` triggers an in-place rebuild when a host is alive and launches one when it is not.
- Layered components: `src/store.ts` (composition root), `src/state/` (reactive slices), `src/lib/` (pure helpers), `src/ui/` (primitives/page layout/format), `src/api.ts`, `src/types.ts`, page shells in `src/components/` and feature groups `src/components/{chat,inspector,settings,team}/`.
- See [apps/desktop/ui/README.md](apps/desktop/ui/README.md).

## CLI

```bash
forge run [--workspace DIR] [options] <prompt>
  --read-only | --ask | --worktree (LayerFS isolated export kept after run) | --verify L1..L5
  --context-mode               # expose ctx_* tools, index large output locally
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

- **Tools**: `read_file` (chunked with `nextOffset`, duplicate-read dedup), `read_files`, `read_ranges`, `query_json`, `get_file_outline`, `read_symbols`, `get_public_api`, `read_reference`, `codegraph_context`, `codegraph_impact`, `engineering_context`, `replace_symbol_body`, `list_files`, `search_code`, `write_file`, `edit_file` (blake3 `expected_hash` guard), `run_command` (program+args, timeout, env filter, resource leases, supervised process group + journal), `get_project_info`, `team_publish`/`team_inbox`. Team `implement` workers fail without a successful write/edit; `submit_result` with `blocked`/`failed` overrides a clean exit.
- **Context Mode (opt-in)**: `ctx_execute`, `ctx_batch`, `ctx_index`, `ctx_search`, `ctx_stats`, `ctx_purge` through the same `ToolGateway`; large outputs are indexed into a per-workspace SQLite store (migration `0022_context_mode`) and only bounded previews return to the model. Enabled via Settings → 通用 (`contextMode`) or `--context-mode`.
- **Durable execution and recovery**: resume cursors, append-only checkpoints, cross-process leases with heartbeat and generation fencing (migration `0023_run_resume`); `forge recover` and `--resume-run` reconcile edit intents and resume CLI and desktop runs. Team resume keeps `succeeded`/`skipped` tasks and restores handoffs and contracts.
- **Verification**: `.agent/project.toml` `[[commands]]` capabilities (`type-check`, `lint`, `targeted-test`, `test`, `integration-test`, `verify`) with Cargo/npm fallback; L1–L5 plans, structured results and content-addressed cache. Resource leases, check-level incremental cache and `forge inspect` / `forge run profile|critical-path|waste|tools|timeline|compare` observability. `forge-environment` provides the process supervisor and resource coordinator; `forge-intelligence` facts/contracts/probes/handoffs/worker pool/model router.
- **Memory Center**: three layers — repository rules (`AGENTS.md`/`CLAUDE.md`/`.agent/memory.md` in the target project), project knowledge (`knowledge_items`), and automatic experiences — ranked by task query and agent/skills facets; `memory_search`/`memory_get` for on-demand retrieval; Playbook compilation (migration `0027`).
- **Self-evolution**: retro candidates and `KnowledgeService::complete_evolution` after each run (confidence updates and promotion thresholds), plus the Evolution Engine (migrations `0019`/`0025`): opportunities, proposals, experiments, evidence-gated promotion and rollback; `forge evolution ...`.
- **Fabric, CodeGraph and Lab**: BLAKE3 content-addressed object store and snapshots (`forge-artifacts`), local CodeGraph and Engineering Graph (`engineering_context`), frozen `ExecutionManifest` and observations, independent fixture evaluation (`forge evaluate`, fixtures in `benchmarks/fixtures/foundation`), workspace layers/materialization, Action Graph test impact (`forge actions`), and Forge Lab candidates/bundles/harness with macOS Seatbelt builds (`forge lab`, migration `0020`).
- **Agents, conversations, teams**: versioned agents (`forge agent`, built-in presets), persistent conversations + attachments (`forge conversation`), team templates/instances, capability-based team recommendation (`forge team recommend`), durable mailbox/blackboard, pluggable workspace backends (`Shared`, `NativeClone`, `GitWorktree`, `LayerFS`).
- **Model providers and MCP**: Forge-managed `models.json` + `auth.json` shared by UI and CLI (`PI_CODING_AGENT_DIR`); stdio MCP client in `crates/forge-tools/src/mcp.rs` configured via project/global JSON.
- **Remote host and provider SDK**: token-authenticated HTTP host (`forge serve`), `DiscoveryProvider` / `VerificationProvider` / `ContextProvider` traits (`forge-provider-sdk`, `.agent/providers.toml`, `forge providers list`).

## Project layout

```
apps/cli, apps/desktop/ui (NSH)   runtime/pi (Pi SDK adapter)   migrations/ (SQL)
crates/
  forge-domain       ids/models/state enums/planning/paths/errors, TaskGraph
  forge-protocol     JSON-RPC runtime + tool wire types, app DTOs
  forge-store        SQLite migrations, repositories, durable events, edit journal, snapshots
  forge-runtime      Pi child process, RPC client, Mock/Replay runtime
  forge-tools        ToolGateway, policies/approvals, scoped tools, SessionToolRouter, MCP client
  forge-workspace    LayerFS team workspace backend + WorkspaceBackend seam
  forge-verification VerificationEngine, cache + in-flight dedup
  forge-context      Context Engine + Skill Registry + layered ContextPack
  forge-knowledge    Knowledge/Experience/Retro/Readiness/Effectiveness
  forge-project      project inventory/discovery/index
  forge-execution    DAG scheduler, Actor, state machine, progress, replanning
  forge-mission      mission decisions and scheduling
  forge-mission-runner mission plan execution with isolation, verification and review
  forge-environment  process supervisor/journal, resource coordinator, sandbox, preflight
  forge-intelligence facts, contracts, probes/progress, diagnostics, handoff, worker pool, model router
  forge-artifacts    BLAKE3 content-addressed artifact store
  forge-codegraph    local CodeGraph provider + impact analysis
  forge-application  Forge facade/services (agents, conversations, teams, evolution, lab)
  forge-evaluation   benchmark fixture/variant runner
  forge-observability spans/analytics/waste/profile/compare
  forge-provider-sdk discovery/verification/context providers
  forge-host         token-authenticated HTTP host
  forge-nsh          NSH DTO bridge (transactional snapshot + dispatch)
```

Also in the repository: `resources/` (skills, profiles, policies, file-icon pack), `benchmarks/` (fixtures + benchmark plan), `scripts/`, `.github/workflows/` (CI and packaging).

Local-only, gitignored (not committed): `docs/` design records, `design/` prototypes, `AGENTS.md`/`CLAUDE.md` agent instructions, `.agent/` and `.claude/` agent state/skills, `.codegraph/` index data, and build/package outputs (`target/`, `dist/`, `.nsh/`, `node_modules/`).

## Status and known limitations

- Storage uses `rusqlite` (not SQLx); UUIDs are v4 string IDs.
- Desktop Team mode matches the CLI on core safety gates but uses its own prompt/context path rather than the CLI ContextPack and contract registry readiness.
- Lab candidate builds and bundles use macOS Seatbelt (`/usr/bin/sandbox-exec`); Seatbelt-dependent tests run only on macOS.
- LayerFS team isolation requires `layerfs` + `layerfs-daemon` on `PATH` or `FORGE_LAYERFS_BIN`.
- `nsh test` runs `ext/ui-native` cargo tests plus the NSH test files under `apps/desktop/ui` (`App.test.tsx`, `tests/unit/*.test.ts`, `tests/ui/*.test.tsx`); live model e2e tests are skipped by default.
