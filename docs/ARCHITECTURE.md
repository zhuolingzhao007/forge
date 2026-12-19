# Architecture (current)

- **Rust Core** is the only state and policy owner. All project tool calls go through `ToolHandler` in `crates/forge-runtime`.
- **Pi Runtime** is a managed Node.js child process. It owns model calls, the agent loop, and context; it never touches the filesystem directly in M0.
- **Transport** is NDJSON JSON-RPC 2.0 over stdin/stdout. stderr is diagnostics only.
- **Tool path**: Pi custom tool → `tool.execute` request to Rust → `ToolHandler` → JSON-RPC response → Pi. Tool-level failures are structured results, not protocol errors.

Crates: `forge-protocol` (wire types), `forge-runtime` (Pi child process + RPC), `forge-domain` (IDs, models, TaskGraph, PlanLint), `forge-storage` (SQLite migrations + repositories + event store), `forge-core` (Forge facade, ToolGateway, VerificationEngine, WorkspaceManager), `apps/cli`.

Design decisions follow the Forge TDD §29 ADR table. NSH UI (`apps/desktop/ui`) embeds `forge-core` and reads the SQLite store; `forge snapshot` exposes the same view-model for other clients.


## v0.3 additions (in-process modules, per §1.1 early-stage guidance)

- State machine: `forge-core::state_machine` (typed TaskTransition).
- Progress analysis: `forge-core::progress` (oscillation, repeated failure, stagnation, cost).
- Metrics: `forge-core::metrics` (span union, duplicate read fingerprints).
- Context/Skills: `forge-core::context`, `forge-core::skills`, `resources/skills/*`.
- Storage: transactional `transition_run_with_event` / `insert_run_with_event` (state + durable event one commit).
- Recovery: `forge recover [--mark-paused]`.
