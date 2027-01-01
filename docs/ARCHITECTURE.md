# Forge architecture

Rust owns execution policy and durable state. The NSH desktop is the product entry point. The desktop keeps reactive view state in NSH, and Pi runs model calls and the agent loop in a managed Node.js child process.

## Runtime and tools

```mermaid
flowchart LR
    UI[NSH views] --> Store[State slices] --> API[api / ForgeApi.request] --> Native[ui-native]
    Native --> App[forge-application]
    Native --> Mission[forge-mission]
    Mission --> DB
    App --> DB[forge-store / SQLite]
    Native --> Runner[forge-mission-runner]
    Runner --> Mission
    Runner --> Merge[forge-workspace / MergeWorkspace]
    Merge --> CAS[forge-artifacts / ObjectStore]
    CAS --> DB
    DB -. committed Mission changes .-> Native
    Native -. sync/wait .-> Store
    Runner --> Runtime[forge-runtime]
    Native --> Runtime
    Runtime <-->|JSON-RPC| Pi[runtime/pi]
    Runtime -->|tool.execute| Handler[forge-protocol / ToolHandler]
    Tools[forge-tools / ToolGateway] -->|implements| Handler
```

- `forge-protocol` owns the wire types and `ToolHandler`. The host injects a `ToolGateway` or a per-session `SessionToolRouter`. Add tool execution and approval checks in `forge-tools` and declare the matching Pi tool schema. Tool failures travel as structured results. See [Runtime protocol](RUNTIME_PROTOCOL.md).
- `forge-runtime` manages the child and routes NDJSON messages over stdin/stdout. Subscribe to the session before prompting and match the invocation ID so a reused session ignores previous turns. Disconnecting closes the event streams and pending RPCs.
- Desktop and Mission share `forge_runtime::session::run_prompt_turn` for event delivery, token usage, timeouts and cleanup. The desktop manages exclusive session leases. Mission adds a first-event deadline, model failover and warm session reuse.

## Project lifecycle

~~~mermaid
flowchart LR
    UI[Project card and picker] -->|project/prepare| Ws[forge-application / workspaces]
    Ws -->|project ID and root| S[forge-store / forge.db]
    Ws --> D[Discovery, preflight, verification plan]
    Ws -->|project changes| Wait[sync/wait]
    Wait -->|project/status| UI
    Clients[Chat, mentions, graph view, Mission and verification] --> G[CodeGraphProvider]
    G -->|project| Ws
    Ws -->|built-in| I[(projects / projectId / graph.db)]
    Ws -->|opt-in| E[CodeGraph CLI in selected directory]
    G -->|leased slot| L[Local files and matching indexed symbols]
~~~

- `ProjectService` resolves the canonical root. `Storage::register_project` returns the persisted ID under a single writer transaction. Migration `0036` adds directory and Git identity. A confirmed move retains the ID. A confirmed replacement detaches the old binding and allocates a new ID. Validate both fields whenever a caller supplies both.
- `WorkspaceRegistry` shares a worker per active checkout and evicts idle entries. A persisted preference selects the provider, module, pause and collapsed state. File events, tool writes and actual merge installations invalidate affected paths. Reopening and uncertain changes reconcile against the filesystem. The graph publishes only committed generations. The main database owns history, knowledge and recovery. A graph update can retry independently.
- Use `Forge::workspace_graph` for the main workspace and `slot_graph` with a unique lease identity for each isolated attempt. A slot can reuse definitions with matching hashes. Writes, deletes, selection, verification plans and cache keys follow the real workspace. Incomplete mappings expand the declared test set. Record the budgeted prompt and discarded items through `context.manifest`.
- The project dialog requests architecture analysis explicitly. The application selects sources and rejects outdated responses. The host runs a single Pi prompt. Users can edit the result, save project knowledge, or review and confirm a file change. See [project initialization, trade-offs and validation](PROJECT_INITIALIZATION.md).

## State and execution

- `forge-domain` supplies IDs, models and transitions. `forge-application::Forge` gives hosts access to application services. The native bridge resolves settings and user interactions. `forge-host` and `forge-nsh` remain optional Rust libraries. The desktop talks to the embedded services directly.
- Chat prepares IDs with `PreparedTurn` before staging attachments. `PreparedTurn::start` binds the run and thread, records creation and execution events, creates the recovery cursor, first checkpoint and lease in one SQLite transaction. `RunExecution` handles heartbeat, checkpoints for mutating tools and terminal persistence. A file lock under `session-locks` serializes prompting and manual compaction on the same Pi history across desktop instances.
- Completion atomically stores the transcript, status, events, checkpoint and cursor. Only then can the desktop publish a successful terminal frame. A failed commit sets `saveFailed` so the UI can show the unsaved answer. Continuing interrupted chat starts a new turn in the same thread. See [UI contract](NSH_UI.md).
- `forge_mission::service::MissionService` decides commands and reconciles the task graph. `forge-mission-runner` drives Pi, isolation, verification and review. UI commands check the expected sequence. Worker transactions additionally check the mission ID, owner, generation and deadline. Other instances can answer approvals or pause a task. Sequence conflicts cause a fresh decision with up to two retries.
- A Mission lease lasts 30 seconds. The owner renews every 10 seconds. Startup and a 10-second sweep discover unowned or expired work. Migration `0034` marks previously running missions for takeover. An expired owner with unfinished attempts triggers interruption handling for that Mission. L0/L1 pause for a person, L2+ reschedule. Clean release preserves the generation counter. Terminal, archived and paused work loses its lease.
- With `layerfs` installed (`auto`, the default), every Mission write attempt runs isolated: `forge-workspace::layerfs` keeps one LayerFS project per workspace root under `<data_dir>/layerfs`: `base` mirrors the user's directory without secrets and git-ignored build output, and each attempt mounts its own branch with `--host`. The change set is the commit diff filtered by git ignore rules, so command edits count. Integration is serialized per project: the attempt is three-way merged with anything landed since its fork, the combined tree is verified again, and only then written back.
- Without `layerfs` there is no isolation: `auto` and `shared` attempts write the project directory itself, guarded only by `writeScope`, and their change set comes from write-tool events. `layerfs` as an explicit mode fails instead.
- An isolated attempt pins its verified file contents in the object store and commit `AttemptSubmitted`, the `0035` manifest and its object references in one transaction.
- Recovery handles pending merges before scheduling new work. `MergeWorkspace` preflights the batch, rechecks attempt ownership and the destination before each write, skips matching targets and verifies the final contents. A second transaction accepts the attempt and releases the manifest and references. A crash between these steps can leave a partially installed batch. Replay uses the original attempt and its recorded before and after versions.
- A conflict, invalid journal or unavailable source pauses the Mission. Pausing keeps a pending merge. Cancellation releases the journal and preserves installed files. Pending merges block rollback, fork and adoption. Fork and adoption also require active worker attempts to finish or pause because their leases belong to the original Mission. Older interrupted submissions with changed files and no journal require inspection.
- The bridge publishes in-process change hints after live mutations, project preparation changes and committed Mission updates. An active client uses `/sync/wait` for wakeups and reads incremental state with independent cursors. Bounded reconciliation covers other processes and missed wakeups. See [UI contract](NSH_UI.md#change-notifications).
- Lab uses a sandboxed `ui-native` test host for L5 bootstrap and agent replay. The desktop artifact comes from NSH. See [Evolution](EVOLUTION.md) for packaging, activation and rollback.

## Extending the desktop

Paths below are relative to `apps/desktop/ui`.

1. Add navigation metadata in `src/lib/navigation.ts` or `src/lib/settings.ts`. Register the view in the corresponding typed page table in `App.tsx` or `src/components/SettingsDialog.tsx`. `PageOutlet` mounts the active page and runs its optional loader on entry or when its reactive dependency changes.
2. Put feature state and actions in `src/state/`. Compose them in `src/store.ts`, keeping internal callbacks local and passing views the fields they consume. Project-bound features can use `ProjectContext`. Invalidate stale responses on selection changes and clear project-specific caches in `resetProjectState`.
3. Declare routes and their request and response types in `src/api.ts` or `src/api/`. Shared Rust DTOs generate `src/api/generated.ts`. Use the [desktop contract workflow](../apps/desktop/ui/README.md#route-contracts) to update declarations and test doubles. Call Rust through `src/api.ts`. The native entry in `ext/ui-native/src/lib.rs` dispatches engineering requests by prefix. Graph, Fabric, Lab and Evolution each have a matching state module and native handler in `ext/ui-native/src/engineering/`. Add routes to the owning handler and reuse shared parameter and workspace parsing in `engineering.rs`.
