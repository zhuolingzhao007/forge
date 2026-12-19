# ADR-001: M0 process and tool boundary

Status: Accepted (implements TDD ADR-001..007, 019 for Milestone 0)

## Decision

- Rust owns the application and all deterministic policy.
- Pi SDK runs in a separate Node.js child process (one shared runtime, one trusted session in M0).
- Bidirectional JSON-RPC 2.0 over NDJSON stdio; reader/writer/dispatcher are separate tasks so a pending prompt cannot block incoming `tool.execute` requests.
- Every project tool call, including `read_file`, goes through Rust's `ToolGateway` (`ToolHandler`).
- Pi custom `ResourceLoader` disables auto-discovery of extensions/skills/context; only allowlisted tools are enabled.

## Consequences

- Adding a tool requires a Rust handler and a matching TypeScript descriptor.
- Multi-session, persistence, and UI layers can be added without changing this transport.

## Follow-up

- `forge-domain`, `forge-storage`, `forge-core` now exist and implement task graph/lint, SQLite persistence, tool gateway with write policies and hash-guarded edits, verification engine (L1–L5), and git worktrees.
- The Pi `ResourceLoader` remains empty and Pi built-in tools remain disabled; write/edit are Rust custom tools behind `ToolGateway`.
- Default session model now falls back to the first available Pi model instead of a stale `settings.json` default.
