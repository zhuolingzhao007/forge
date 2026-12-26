# Forge architecture

Rust owns execution policy and durable state. The desktop and CLI compose the same Rust services. The desktop keeps reactive view state in NSH, and Pi runs model calls and the agent loop in a managed Node.js child process.

## Runtime and tools

```mermaid
flowchart LR
    UI[NSH views] --> Store[State slices] --> API[api / ForgeApi.request] --> Native[ui-native]
    Native --> App[forge-application]
    CLI[apps/cli] --> App
    App --> DB[forge-store / SQLite]
    Native --> Runner[forge-mission-runner]
    CLI --> Runner
    Runner --> Runtime[forge-runtime]
    Native --> Runtime
    CLI --> Runtime
    Runtime <-->|JSON-RPC| Pi[runtime/pi]
    Runtime -->|tool.execute| Handler[forge-protocol / ToolHandler]
    Tools[forge-tools / ToolGateway] -->|implements| Handler
```

- `forge-protocol` owns the wire types and `ToolHandler`. The host injects a `ToolGateway` or a per-session `SessionToolRouter`. Add tool execution and approval checks in `forge-tools` and declare the matching Pi tool schema. Tool failures travel as structured results. See [Runtime protocol](RUNTIME_PROTOCOL.md).
- `forge-runtime` manages the child and routes NDJSON messages over stdin/stdout. Subscribe to the session before prompting and match the invocation ID so a reused session ignores previous turns. Disconnecting closes the event streams and pending RPCs.
- Desktop and Mission share `forge_runtime::session::run_prompt_turn` for event delivery, token usage, timeouts and cleanup. The desktop manages exclusive session leases. Mission adds a first-event deadline, model failover and warm session reuse. CLI single runs use the session stream directly for terminal output and recovery checkpoints.

## State and execution

- `forge-domain` defines IDs, models and transitions. `forge-application::Forge` coordinates services. `forge-store` commits run creation or transition with the matching durable event. Recovery uses the same store through `forge recover`.
- `forge-mission` owns mission decisions and scheduling. `forge-mission-runner` executes the plan with workspace isolation, verification and review. Shared services include `forge-workspace`, `forge-verification`, `forge-context`, `forge-intelligence` and `forge-observability`.

## Extending the desktop

Paths below are relative to `apps/desktop/ui`.

1. Add navigation metadata in `src/lib/navigation.ts` or `src/lib/settings.ts`. Register the view in the corresponding typed page table in `App.tsx` or `src/components/SettingsDialog.tsx`. `PageOutlet` mounts the active page and runs its optional loader on entry or when its reactive dependency changes.
2. Put feature state and actions in `src/state/`. Compose them in `src/store.ts`, keeping internal callbacks local and passing views the fields they consume. Project-bound features can use `ProjectContext`. Invalidate stale responses on selection changes and clear project-specific caches in `resetProjectState`.
3. Call Rust through `src/api.ts`. The native entry in `ext/ui-native/src/lib.rs` dispatches engineering requests by prefix. Graph, Fabric, Lab and Evolution each have a matching state module and native handler in `ext/ui-native/src/engineering/`. Add routes to the owning handler and reuse shared parameter and workspace parsing in `engineering.rs`.
