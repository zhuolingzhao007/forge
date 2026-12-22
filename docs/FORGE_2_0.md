# Forge 2.0 — Implementation Record

This file maps the Forge 2.0 technical specification (56 chapters, Batches 01–18) to what
is actually implemented in this repository after this incremental refactor, and states
explicitly what is partial or deferred. Existing Run / Resume / Team / Benchmark / Skills /
Recover behavior is preserved; Execution Engine 2.0 work remains in
[`docs/EXECUTION_ENGINE.md`](EXECUTION_ENGINE.md).

## Implementation principle

- Rust remains the single owner of state, policy, tools and scheduling; Pi remains the model
  loop; NSH remains the desktop client.
- Existing modules were extended instead of recreated (`rusqlite` storage retained, v4 string
  IDs retained, two new Rust crates (`forge-artifacts`, `forge-codegraph`) added rather than
  splitting all 30+ spec crates; `forge-environment` / `forge-intelligence` came from the
  Execution Engine 2.0 round).
- Migrations are additive: `0012`–`0016`. No existing migration file changed.
- No new external dependency was added (uses workspace deps: serde, serde_json, toml, blake3,
  uuid, rusqlite, async-trait, tokio, thiserror, similar, globset).

## New / changed crates

| Crate | Role |
|---|---|
| `crates/forge-artifacts` (new) | BLAKE3 content-addressed object store (`objects/b3/<2>/<62>`), `objects/staging` + atomic publish, metadata/references via SQLite, size limit (50 MB), `put_bytes/put_file/put_reader/metadata/read/read_range/retain/release/verify_object`. GC is deferred. |
| `crates/forge-codegraph` (new) | `CodeGraphProvider` trait + `LocalCodeGraphProvider` syntax-level symbols, references, callers/consumers, imports, test references, impact traversal. Provider injectable via `ToolGateway::with_codegraph`. Not incremental. |
| `crates/forge-workspace` (extended) | `backends.rs`: `WorkspaceBackend` trait, `SharedWorkspaceBackend`, `NativeCloneBackend` (APFS `cp -cR`, copy fallback), `GitWorktreeBackend`, base snapshot manifest (`path -> BLAKE3`), checkpoint, diff (`Created/Modified/Deleted`), release, contract tests. |
| `crates/forge-domain` (extended) | Strong IDs + domain models for agents, conversations/messages/attachments, artifacts, teams/instances, collaboration (mailbox/blackboard/handoff). |
| `crates/forge-store` (extended) | New migration modules for agents, conversations, artifacts, teams, collaboration; migration list now 15 entries. |
| `crates/forge-application` (extended) | `agents.rs` (manifest + registry + builtins + tool resolution), `attachments.rs` (processors + base64 + dimensions), `conversations.rs`, `teams.rs` (templates/instances/membership), `team_selection.rs`, `collaboration.rs` (mailbox/blackboard/question resolver/handoff), `Forge::open` builtin seeding + accessors. |
| `crates/forge-tools` (extended) | `codegraph_context` and `codegraph_impact` tools; codegraph provider field. |
| `runtime/pi/src/runtime.ts` (extended) | Allowlist + schemas for the two CodeGraph tools (allowlist is derived from `TOOL_SCHEMAS`). |
| `apps/cli` (extended) | New modules: `agent_cli.rs`, `conversation_cli.rs`, `team_cli.rs`, `codegraph_cli.rs`; `forge run` flags `--agent`, `--conversation`; `forge team` flags `--team`, `--team-instance`; plan task `agent`; team assignment/prompt/model/tool/status wiring. |

## Migrations (additive)

| Version | Tables |
|---|---|
| `0012_agents` | `agent_definitions`, `agent_revisions` |
| `0013_conversations` | `conversations`, `conversation_participants`, `messages`, `attachments`, `message_attachments` |
| `0014_artifacts` | `artifacts`, `artifact_references` |
| `0015_teams` | `team_definitions`, `team_revisions`, `team_instances`, `agent_instances`, `team_members` |
| `0016_team_collab` | `agent_mailbox`, `blackboard_entries`, `team_handoffs` |

`agent_definitions` / `team_definitions` keep immutable JSON revisions; running objects pin
revision numbers. Built-in agents are seeded idempotently on `Forge::open` (equivalent to the
spec's first-migration seeding, without embedding hashes in SQL). No automatic DB backup
before migration is performed.

## Batch status

Legend: **implemented** (usable end-to-end with tests), **partial** (core pieces working, gaps
listed), **not implemented**.

| Batch | Status | Delivered | Missing / deferred |
|---|---|---|---|
| 01 Agent as first-class object | **implemented (CLI)** | `AgentDefinition`/`AgentRevision`, TOML manifest + `instructions.md` (path-confined), CRUD/revisions/duplicate/activate/archive, content hash, builtins (`builtin:general`, `implementer`, `reviewer`, `rust-engineer`, `nsh-engineer`, `ui-designer`; short aliases resolve to `builtin:`), `forge agent ...`, agent instructions/model policy/skills/tools in `forge run --agent` and team tasks. | NSH Agent Editor/routes; agent evaluation history; persisted measured capability stats. |
| 02 Conversation & attachments | **partial** | Conversation/message content parts/attachment records; CAS artifact store; text/source/markdown/json/image processors (dimensions parsed from PNG/GIF/JPEG/BMP/WebP headers); `forge conversation create|list|show|send`; `forge attachment import`; `forge run --agent --conversation` loads history, records user/assistant turns, links run, forwards trailing user images via `prompt_with_images`. | NSH composer binding; PDF text extraction (stored, status `unsupported`); model modality routing/fallback; message edit/branch/archive; cross-project session reuse policy. |
| 03 Team Builder | **partial** | TeamDefinition/TeamRevision/TeamInstance/AgentInstance, template manifest + inline create, instantiate with lazy sessions, temporary teams, add/remove/replace member, save instance as template, `forge team ...` CLI; `forge team --plan ... --team ID` instantiates and assigns tasks to member agents (prompt/instructions/model policy/tool subset, AgentInstance status + session id updates, TeamInstance finish status). | NSH Team Builder & Team Chat; live mid-run membership re-dispatch; conversion of the old `PlanFile` builder into a shared library (both CLI and desktop still own plan parsing). |
| 04 Observability & resource correctness | **partial (carried from Execution Engine 2.0)** | Model/tool/task spans, waterfall/critical path/waste analytics (`forge inspect`, `forge run profile|critical-path|waste|tools|timeline|compare`), ProcessSupervisor journal/reconcile, ResourceCoordinator host/workspace locks, NSH test/Cargo/simulator resources, file write scope + scheduler ownership serialization, edit-journal recovery reconciliation. | No new cancellation-race fault-injection suite; no full recovery consistency matrix. |
| 05 CodeGraph MVP | **partial** | `CodeGraphProvider` trait, local provider (symbols, definition excerpt, signature, consumers, imports, tests, related symbols; impact BFS), `codegraph_context`/`codegraph_impact` tools, CLI `forge codegraph context|impact|search|index`; existing reference registry, `.ref` read-only support, source read dedup and `query_json` from Execution Engine 2.0. | Incremental file watching/index, tree-sitter/LSP/SCIP/external codegraph MCP adapter, GraphOverlay, graph snapshot persistence (`graph_nodes/graph_edges` tables not added), contract/owner links in context output. |
| 06 workspace backends | **partial** | WorkspaceBackend boundary, shared/native-clone/git-worktree backends, content manifest base snapshot, checkpoint/diff/release, contract tests for all three (isolated modifications, diff, cleanup, probe). | LayerFS/OverlayFS/reflink/remote backends, workspace benchmark suite, backend selection policy, Layer Explorer UI, immutable base snapshot copy (native clone forks from current source root after manifest capture). Team isolation was later unified on `LayerFsRun` (LayerFS); the git-worktree backend, `WorktreePool` and `WorkspaceManager` worktree helpers were removed (the CLI `--worktree` flag now means LayerFS isolated export). |
| 07 Dynamic team & messages | **partial** | Durable mailbox (at-least-once idempotent delivery, per-recipient sequence, consume), blackboard (monotonic key revisions, latest/prefix queries), question resolver (contracts/decisions/facts/answers first, depth + pending limits escalate), structured handoff persistence; handoff recorded on member replacement; CLI `forge team post|board|ask|answer|inbox|consume|handoff`. | Running workers do not consume mailbox/blackboard automatically; no `team.ask`/`team.delegate` tools in ToolGateway/runtime; no question dependency graph; no mid-run user-instruction tightening of tool policy. |
| 08 Capability & auto-teaming | **partial** | Deterministic `select_team`: hard filter (pinned/excluded/min level), normalized weighted score, hierarchical capability matching, greedy set-cover and bounded exhaustive search (≤14 candidates, ≤4 agents), Pareto-like alternatives (minimal/balanced/fastest), budget guards (`max_agents`, `max_cost`, `max_total_ms`), incomplete reporting; `forge team recommend --require ...`; tests for coverage, pinning/exclusion, budgets, minimal teams. | Persistent capability registry/measured evaluation, semantic requirement extraction from natural requests, NSH Recommend Team, dynamic specialist request, collaboration overhead simulation. |
| 09 Contract-first workflow | **partial (carried from Execution Engine 2.0)** | `ContractRegistry`/`PlanContract`, frozen contracts ready, duplicate/ownership validation, non-frozen consumer→owner implicit dependency, plan lint + performance lint, critical-height scheduler, task completion marked once, contract snapshot artifact in run dir. | Workflow IR types/compiler, declarative `NodeCondition`, `PlanPatch` incremental replanning, live contract-change notification/evidence invalidation for consumers, `contract.*` tools. |
| 10 Worker pool & Context Engine | **partial (carried from Execution Engine 2.0)** | WorkerPool affinity/session reuse with budgets/reset, stable system prefix + layered ContextPack, knowledge/skills injection, factual store, prompt cache/token metrics, structured handoffs. | Full ContextProvider pipeline, persisted ContextManifest per invocation, Graph-based context selection, automatic context delta invalidation for long sessions, Skill Selection phase-aware compilation. |
| 11 Incremental verification & integration | **partial** | Check-level + plan-level verification cache keyed on workspace state/config, in-flight dedup, resource-managed supervised checks, diagnostics aggregation/feedback, BuildFingerprint + BuildCoordinator single-flight library, project components index. | Incremental integration coordinator (base/current/candidate merge revisions), Test Impact Analysis mapping changed symbols→tests with reliability labels, acceptance baseline artifacts, final quality gate product, build coordinator wired into verification. |
| 12 Progress & advanced recovery | **partial (carried from Execution Engine 2.0)** | ProgressTracker (request/without-edit budgets, warnings/intervention), ProbeManager (success cache, repeat-failure block, reset on edit), verification diagnostics parser/dedup, edit journal reconciliation, process reconciliation on run/team/recover. | Oscillation detection, structured checkpoint transfer across agents, runtime crash/layer recovery orchestration, strategy-switching interventions beyond abort. |
| 13 Benchmark engineering | **partial (pre-existing)** | Benchmark fixture/variant runner with repetitions/pass rate/average duration, evaluation_runs storage, `forge benchmark`; model/tool/resource metrics via inspect/analytics. | Independent evaluator isolation, environment/model fingerprints, cold/warm cache modes, paired comparisons, Sanguo B01–B20 fixture suite, performance dashboard. |
| 14 Knowledge & skill evolution | **partial (pre-existing)** | Knowledge items, experiences, automatic `run_evolution`/retro, approve/reject, dependency invalidation, readiness audit, knowledge effectiveness, skill registry + `forge skills evaluate`. | New observation store/pipeline, versioned knowledge/skill revisions, knowledge application tracking (selected/injected tokens/outcome), knowledge candidate benchmark & promotion/rollback, `automatic_core_updates` safety. |
| 15 Agent & team evolution | **not implemented** | — | Agent performance profile/mutations/candidates/evaluation; team strategy simulation/candidates; revision promotion & rollback; Evolution Center UI. |
| 16 Tool evolution & Technology Radar | **not implemented** | Basic provider discovery registry exists (`forge-provider-sdk`, `forge providers list`). | Tool n-gram pattern mining, tool candidates, capability gaps, provider contracts/benchmarks/promotion/rollback, technology candidate workflow. |
| 17 Forge self-improvement | **not implemented** | ADR recorded (see `docs/architecture/decisions/README.md`). | Self-project registration, improvement mission, candidate runtime harness, independent regression gate, approved promotion/rollback. |
| 18 Remote Host & production polish | **partial (pre-existing)** | Token-authenticated `forge-host` HTTP endpoints (`/health`, `/snapshot`, `/events`, `/command`), `forge serve`, `forge-provider-sdk`, storage GC for session dirs/evaluation records, mission handoff, SQLite WAL. | Remote transport/auth hardening/device authorization/remote approval/offline event replay, mobile NSH, CAS artifact GC, automatic DB backup/upgrade, runtime packaging/crash diagnostics. |

## CLI reference (new / extended)

```bash
# Agents
forge agent list [--all] [--json]
forge agent create --manifest agents/<id>/agent.toml [--id ID] [--json]
forge agent inspect <id> [--revision N] [--json]
forge agent update <id> --manifest <file>
forge agent duplicate <id> <new-id> [--name NAME]
forge agent activate <id> <revision> | archive <id> | revisions <id>
forge agent run <id> [run options] <prompt>     # example: forge agent run nsh-engineer "解释状态管理"
forge run --agent <id> [--conversation <cid>] [options] <prompt>

# Conversations & attachments
forge conversation create [--project DIR] [--title T] [--mode chat|agent|team|mission] [--json]
forge conversation list [--project DIR] [--limit N] [--json]
forge conversation show <id> [--limit N] [--json]
forge conversation send <id> [--text T] [--file PATH]... [--image PATH]... [--from user|system|agent:<id>] [--reply-to MSG] [--json]
forge attachment import <path> [--name NAME] [--json]

# Team builder / collaboration / selection
forge team list | inspect <id> | update <id> --manifest FILE | duplicate | activate | archive | revisions
forge team create --id ID --name NAME [--members a,b] [--coordination adaptive] [--manifest FILE]
forge team instantiate <team-id> [--project DIR] [--conversation CID] [--json]
forge team temporary --agents a,b [--name NAME] [--project DIR] [--conversation CID]
forge team instances [--limit N] [--json]
forge team add-member <instance-id> <agent> [--responsibility TEXT] [--origin user_selected|auto_selected|temporary_specialist|delegated]
forge team remove-member <instance-id> <agent-or-instance-id> [--mode drain|transfer|cancel] [--replacement AGENT]
forge team replace-member <instance-id> <old-agent> <new-agent> [--responsibility TEXT]
forge team save-template <instance-id> [--id ID] [--name NAME]
forge team recommend --require CAP[:LEVEL]... [--pinned a,b] [--excluded c] [--max-agents N] [--mode minimal|balanced|fastest] [--json]
forge team post <instance-id> <key> <value...> [--kind ...] [--author ID]
forge team board <instance-id> [--prefix P] [--json]
forge team ask <instance-id> <from> <to> <question...> [--contract KEY] [--question-id ID] [--subject S] [--depth N] [--json]
forge team answer <from> <to> <question-id> <answer...> [--evidence E]
forge team inbox <recipient> [--all] [--limit N] [--json]
forge team consume <recipient> <message-id>
forge team handoff <instance-id> <agent-or-instance-id> [--objective TEXT] [--remaining TEXT]...

# CodeGraph
forge codegraph context <symbol> [--workspace DIR] [--depth N] [--max-tokens N] [--json]
forge codegraph impact <symbol> [--depth N] [--json]
forge codegraph search <query> [--limit N] [--json]
forge codegraph index [--data-dir DIR]     # persists symbols via forge-project index

# Team execution with agents
forge team --plan plan.json --team <team-id> [--max-agents N] [--verify L2]
# plan task may pin an agent: {"id":"ui","objective":"...","agent":"nsh-engineer","write_scope":["src/ui/**"]}
```

`forge team` dispatches to the Team Builder only for the subcommand words above; the existing
`forge team --plan ...` execution path and `forge run` prompts are unchanged when no
new flags/subcommands are used.

## Agent manifest example (`agents/nsh-engineer/agent.toml`)

```toml
[agent]
id = "nsh-engineer"
name = "NSH Engineer"
version = "1.0.0"
description = "NSH application engineer"

[instructions]
source = "instructions.md"       # relative, confined to manifest directory; or `text = "..."`

[model]
strategy = "adaptive"
preferred_tier = "strong"
allow_fallback = true
# provider = "magpie"           # optional explicit binding; CLI --provider/--model wins
# model = "mistral/mistral-5-flash"

[capabilities]
provides = ["framework.nsh", "ui.layout", "ui.reactive", "native.bridge"]

[skills]
required = ["implement-feature"]
optional = ["review-changes"]

[tools]
required = ["source.context", "source.read", "source.edit", "verification.request", "result.submit"]
optional = ["codegraph.context", "codegraph.impact"]

[context]
max_initial_tokens = 16000

[collaboration]
can_delegate = true

[evolution]
collect_observations = true
```

Tool names may use concrete tool names (`read_file`) or spec dotted aliases (`source.read`,
`source.edit`, `result.submit`, `codegraph.context`, ...). Unknown required tools produce
warnings and are not granted; an empty requirement list means all available tools. Tool
selection only narrows access; it cannot bypass `ToolGateway` policies/hashes/sandboxing.

Team template example:

```toml
[team]
id = "game-development"
name = "Game Development Team"
version = "1.0.0"
description = "Cross-platform game development team."

[coordination]
mode = "adaptive"

[membership]
dynamic = true
allow_temporary_agents = true
max_members = 8
max_active_agents = 4

[[members]]
agent = "rust-engineer"
responsibility = "Core game implementation"
required = true

[[members]]
agent = "nsh-engineer"
responsibility = "Cross-platform UI"
required = true

[execution]
planning = "adaptive"
workspace = "auto"
integration = "incremental"

[communication]
broadcast = "restricted"
prefer_artifacts = true
prefer_contracts = true

[evolution]
enabled = true
```

## Selection algorithm (Batch 08)

`select_team` in `crates/forge-application/src/team_selection.rs`:

1. Pinned agents are always included (pinned ∩ excluded is an error; pinned count over budget is
   an error); excluded agents are filtered out; no-capability candidates are dropped unless pinned.
2. Capability coverage is hierarchical (`ui` covered by `ui.layout`; exact or descendant plus a
   few aliases such as `testing`/`review`/`implementation`). Minimum level is enforced.
3. Score combines normalized capability coverage, historical quality, project affinity, context
   reuse, cost, delay and coordination weight (configurable via `SelectionPolicy`).
4. Greedy incremental set-cover over mandatory requirements produces a fallback; when eligible
   candidates ≤ 14 and `max_agents` ≤ 4, all combinations up to the budget are evaluated and
   filtered by `max_cost`/`max_total_ms`; minimal/balanced/fastest alternatives are returned.
5. Mandatory requirements that cannot be covered are reported in `uncovered` with
   `complete=false`; the system never fabricates coverage. Empty requirements select no team.

## Deviations and honest limitations

- Storage is still `rusqlite` (`Storage` with a mutex-protected connection, WAL + NORMAL); the
  spec's SQLx/read-pool split was intentionally not adopted to avoid a high-risk rewrite. The
  single write path is sufficient for current local-first workloads.
- IDs remain UUID v4 strings (existing `id_type!` convention) instead of UUID v7.
- New domain/service logic lives in `forge-application` + `forge-artifacts` +
  `forge-codegraph` + `forge-workspace` rather than the spec's ~30-crate layout.
- No auto-backup before applying migrations `0012`–`0016`.
- Local CodeGraph is syntax-level (line scanning + identifier references), not semantic
  tree-sitter/LSP; `freshness` is always `current`; no incremental index/watcher.
- `NativeCloneBackend` clones the source root at fork time and uses a manifest captured at
  `create_base`; if the user edits the source between those calls, diff will include those
  changes (base snapshot is not an immutable copied tree).
- `SharedWorkspaceBackend` intentionally edits the source root; isolated backends leave it
  untouched (covered by contract tests).
- Built-in `nsh-engineer` etc. share the short alias namespace with user agents; a user agent
  named `nsh-engineer` shadows the builtin even after archival.
- Team execution currently picks an agent per plan task at start (explicit `agent` or scoring
  + load balancing); it does not dynamically reassign running tasks or consume mailbox/blackboard
  messages inside the worker loop.
- `forge run --conversation` sends images only from the trailing user turn (until the next
  agent message) to avoid resending stale images; assistant message status records agent
  execution outcome, not later verification outcome.
- `forge team --team` instantiates the team before plan lint/graph validation; an invalid plan
  can leave an unused active team instance (no cleanup command yet).
- Desktop `ui-native` compiles against the extended `Forge` struct (`data_dir` field +
  builtin seeding on open) but exposes no new `/agents`, `/conversations`, `/teams` routes or
  NSH screens yet; new features are CLI-first.
- Tool names are snake_case; spec dotted names are accepted in agent manifests through aliases.

## Verification performed in this environment

- `cargo test --workspace`: **170 passed, 0 failed** at the Forge 2.0 round (219 after the
  Advanced Architecture completion rounds — see `docs/FORGE_ADVANCED.md` and
  `docs/ADVANCED_COMPLETION_PLAN.md`) across 43 test binaries/suites (includes new tests
  for agents, artifacts/CAS, conversations/attachments, teams, selection, collaboration,
  codegraph, workspace backends, store migrations, CLI helpers, Fabric layers,
  materialization, graph overlay, semantic editing and independent evaluation).
- `pnpm build:runtime` clean; `pnpm --filter @forge/pi-runtime test`: **5 passed, 0 failed**.
- `cd apps/desktop/ui && nsh check`: **No type errors** (ui-native + nsh-shadcn build OK).
- `forge doctor --data-dir /tmp/forge2-doctor --workspace .`: database 15 migrations applied;
  node v24.23.0 ok; pi runtime ok; project preflight ok (warning: no `.agent/project.toml`).
- Upgrade path: a DB built with only the previous 10 migrations (0001–0011) opened cleanly
  with the new binary; migrations upgraded to 15, builtin agents were seeded, and existing
  project/run rows survived.
- CLI smoke (temp `/tmp/forge2-smoke`): builtins listing, manifest create/inspect/update/
  activate/duplicate/archive, conversation with markdown + PNG attachments (402×874 detected),
  team create/instantiate/add/replace/remove/save-template, `team recommend` complete
  selection, blackboard/ask/answer/handoff, codegraph search/context/impact.
- Not run: live model calls through `forge agent run` / `forge team --team` (requires model
  provider availability/credentials); no Sanguo end-to-end benchmark rerun in this turn.

## Recommended next batches

1. NSH Agent Editor / Conversation binding / Team Builder routes and screens (Batch 01–03 UI).
2. Wire mailbox/blackboard + handoffs into the worker loop and add `team.ask`/`team.delegate`
   tools; live dynamic membership and plan patch/replan (Batch 07 + 09).
3. Incremental integration + test impact analysis + build coordinator integration (Batch 11).
4. Share plan compilation/validation between CLI and desktop; move `forge team` worktree
   creation onto `WorkspaceBackend` and add LayerFS experiment + benchmark (Batch 06).
5. Observation/experiment evolution engine with independent evaluator before any automatic
   promotion (Batches 13–17).
