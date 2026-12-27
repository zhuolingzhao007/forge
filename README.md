# Forge

Forge is a local-first software engineering agent for the macOS NSH desktop. Open a project, start a conversation or team mission, review tool calls and changes, and verify the result in the same workbench.

## Architecture

```text
NSH views → state modules → api → ForgeApi.request (ui-native)
                                  ├─ forge-application   ordinary runs and project services
                                  ├─ forge-mission       decisions and scheduling
                                  └─ forge-mission-runner  planning, execution and review
                                         │
               Shared Rust services ─────┼─ forge-store → SQLite
                                         ├─ forge-tools → scoped tools and approvals
                                         └─ forge-runtime ↔ Pi (Node.js child over NDJSON)
```

- Views own interaction state. The native bridge resolves desktop settings, routes requests and projects progress. Put reusable execution rules in the owning Rust service so another host can use the same contracts.
- Ordinary chat uses `PreparedTurn` and `RunExecution` in `forge-application`. Starting a turn commits the run, thread, events, checkpoint, recovery cursor and lease together. Completion commits the transcript, terminal status and cursor before publishing the final live frame. Continuing interrupted chat starts a new turn on the existing thread.
- Missions use their own event stream. SQLite checks the expected sequence and worker lease on writes. Expired ownership triggers recovery for that mission. The default `slot` mode uses locked workspace copies for isolated tasks, checks the baseline before merging edits and reports conflicts. `shared` runs directly in the project.
- Both paths use `forge_runtime::session::run_prompt_turn`. Pi runs the model loop. Rust routes tools by session, enforces the allowlist, approvals, path and write scopes, and checks `expected_hash` before edits.

Forge stores state under `$FORGE_DATA_DIR` (default `~/.forge`). Migration `0034` marks previously running missions for one recovery pass. Close older Forge instances before opening the same data directory with this version.

## Build & test

Prerequisites: current stable Rust (1.89+ for file locks), Node.js 24 + pnpm 10, and NSH for the desktop app (`curl -fsSL https://nsh.dev/install.sh | sh`, version `0.10.1`).

```bash
pnpm install --frozen-lockfile
pnpm build:runtime                     # build runtime/pi/dist/main.js
cargo test --workspace --locked        # Rust services
pnpm --filter @forge/pi-runtime test   # Pi runtime Node tests
cd apps/desktop/ui
nsh check
nsh test                               # native bridge, TS units and headless UI
nsh run .                              # macOS workbench
```

`scripts/agent-test.sh run <rust|ui|runtime|full>` wraps the same scopes with a result cache; it requires a local `.claude/agent-test.conf` (not tracked).

## CI and packaging

[CI](.github/workflows/ci.yml) checks the Rust workspace on Linux, builds and tests Pi, and checks the desktop app and its tests on macOS. The [Package workflow](.github/workflows/package.yml) runs on `v*` tags or manual dispatch. It packages the macOS app with `nsh package`, stages the production Pi runtime and resources, and uploads one desktop zip. A tag also publishes the zip to GitHub Releases.

Keep `runtime/pi` and `resources` beside the extracted `.app`, or set `FORGE_RUNTIME_DIR` and `FORGE_RESOURCES_DIR`. Node.js must be on `PATH`.

## Desktop

`apps/desktop/ui` is an end-to-end workbench (no terminal required): open a project with the native folder picker, describe a task, and watch a real Pi agent run with streaming text/tool steps, approval prompts, run events, metrics and history. Navigation covers 对话 / 团队 plus 工程 (Git / 验证 / 代码图); skills, memory, evolution, lab and virtual-layer views live in Settings.

UI development notes:

- TSX + `nsh-shadcn`, Rust bridge in `apps/desktop/ui/ext/ui-native`.
- Start the dev host with the cached Cargo fork so builds reuse `~/.cargo/targets`:
  `cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$PATH" nsh run .`
- TSX edits hot-reload in place; Rust edits rebuild while the app keeps running and are applied in place. Do not restart the host for code changes: `scripts/restart-ui.sh` triggers an in-place rebuild when a host is alive and launches one when it is not.
- Layered components: `src/store.ts` (composition root), `src/state/` (reactive slices), `src/lib/` (pure helpers), `src/ui/` (primitives/page layout/format), `src/api.ts`, `src/types.ts`, page shells in `src/components/` and feature groups `src/components/{chat,inspector,settings,mission}/`.
- See [apps/desktop/ui/README.md](apps/desktop/ui/README.md).

## Capabilities

- **Tools**: `read_file` (chunked with `nextOffset`, duplicate-read dedup), `read_files`, `read_ranges`, `query_json`, `get_file_outline`, `read_symbols`, `get_public_api`, `read_reference`, `codegraph_context`, `codegraph_impact`, `engineering_context`, `replace_symbol_body`, `list_files`, `search_code`, `write_file`, `edit_file` (blake3 `expected_hash` guard), `run_command` (program+args, timeout, env filter, resource leases, supervised process group + journal), `get_project_info`, `team_publish`/`team_inbox`. Team `implement` workers fail without a successful write/edit; `submit_result` with `blocked`/`failed` overrides a clean exit.
- **Context Mode (opt-in)**: `ctx_execute`, `ctx_batch`, `ctx_index`, `ctx_search`, `ctx_stats`, `ctx_purge` through the same `ToolGateway`; large outputs are indexed into a per-workspace SQLite store (migration `0022_context_mode`) and only bounded previews return to the model. Enable `contextMode` in 设置 → 上下文与记忆.
- **Verification**: `.agent/project.toml` `[[commands]]` capabilities (`type-check`, `lint`, `targeted-test`, `test`, `integration-test`, `verify`) with Cargo/npm fallback; L1–L5 plans, structured results and content-addressed cache. The desktop shows check results and per-run tool and model metrics. `forge-environment` provides the process supervisor and resource coordinator; `forge-intelligence` facts/contracts/probes/handoffs/worker pool/model router.
- **Memory Center**: three layers — repository rules (`AGENTS.md`/`CLAUDE.md`/`.agent/memory.md` in the target project), project knowledge (`knowledge_items`), and automatic experiences — ranked by task query and agent/skills facets; `memory_search`/`memory_get` for on-demand retrieval; Playbook compilation (migration `0027`).
- **Self-evolution**: retro candidates and `KnowledgeService::complete_evolution` after each run (confidence updates and promotion thresholds), plus the Evolution Engine (migrations `0019`/`0025`): opportunities, proposals, experiments, evidence-gated promotion and rollback.
- **Fabric, CodeGraph and Lab**. Capture a project snapshot and fork a virtual workspace in 设置 → 虚拟工作层. Lab builds an isolated `ui-native` test host for evaluations and uses NSH output for desktop bundles. The test executable stays in the build slot. Desktop source activation uses the development host. Changes to Rust core crates require rebuilding the host and Pi source changes require a built runtime.
- **Agents, conversations and teams** support versioned presets, persistent history, attachments, task dependencies and human review.
- **Providers and MCP** use Forge-managed `models.json` and `auth.json` (`PI_CODING_AGENT_DIR`) and the stdio MCP client in `crates/forge-tools/src/mcp.rs`. Configure servers in settings or through project/global JSON.

## Project layout

```
apps/desktop/ui (NSH + ui-native)   runtime/pi (Pi SDK adapter)   migrations/ (SQL)
crates/
  forge-domain       ids/models/state enums/planning/paths/errors, TaskGraph
  forge-protocol     JSON-RPC runtime + tool wire types, app DTOs
  forge-store        SQLite migrations, repositories, durable events, edit journal, snapshots
  forge-runtime      Pi child process, RPC client, Mock/Replay runtime
  forge-tools        ToolGateway, policies/approvals, scoped tools, SessionToolRouter, MCP client
  forge-workspace    copy-on-write slot pool, VirtualWorkspace layers, materialization, change sets
  forge-verification VerificationEngine, cache + in-flight dedup
  forge-context      Context Engine + Skill Registry + layered ContextPack
  forge-knowledge    Knowledge/Experience/Retro/Readiness/Effectiveness
  forge-project      project inventory/discovery/index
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
  forge-host         optional authenticated HTTP host library
  forge-nsh          library for transactional snapshots and dispatch
```

Also in the repository: `resources/` (skills, profiles, policies, file-icon pack), `benchmarks/` (fixtures + benchmark plan), `scripts/`, `.github/workflows/` (CI and packaging).

Local-only, gitignored (not committed): `docs/` design records, `design/` prototypes, `AGENTS.md`/`CLAUDE.md` agent instructions, `.agent/` and `.claude/` agent state/skills, `.codegraph/` index data, and build/package outputs (`target/`, `dist/`, `.nsh/`, `node_modules/`).

## Status and known limitations

- Storage uses `rusqlite` (not SQLx); UUIDs are v4 string IDs.
- Lab candidate builds and bundles use macOS Seatbelt (`/usr/bin/sandbox-exec`); Seatbelt-dependent tests run only on macOS.
- Slot isolation uses APFS CoW (`cp -c`) on macOS and falls back to regular file copies on filesystems without copy-on-write.
- `nsh test` runs `ext/ui-native` cargo tests plus the NSH test files under `apps/desktop/ui` (`App.test.tsx`, `tests/unit/*.test.ts`, `tests/ui/*.test.tsx`); live model e2e tests are skipped by default.
