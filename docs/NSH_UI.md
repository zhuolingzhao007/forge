# NSH UI Contract

The NSH desktop app lives in `apps/desktop/ui` (Rust, NSH 0.10.1). It embeds `forge-core` and renders recent projects/runs plus run events from the same SQLite store (`$FORGE_DATA_DIR`, default `~/.forge`). Mutating actions remain CLI-driven until the command bridge is added. The snapshot contract is also available headlessly:

## Snapshot

`forge snapshot [--workspace DIR] [--data-dir DIR] --json` prints JSON matching the UI view-model subset currently backed by SQLite:

```json
{
  "sequence": 42,
  "projects": [{ "id": "...", "name": "demo", "root": "/path", "updatedAt": 0 }],
  "runs": [{ "id": "...", "projectId": "...", "request": "...", "strategy": "focused",
             "status": "completed", "risk": "low", "baseRevision": "abc", "createdAt": 0, "updatedAt": 0 }],
  "tasks": [],
  "approvals": [],
  "verification": []
}
```

`sequence` is the last durable event seq. Reconnect protocol: reload snapshot, then replay events with `seq > sequence` (`forge runs` already reads the same SQLite DB; an NDJSON subscribe endpoint is the next step once the NSH runtime bridge is chosen).

## Interaction mapping

| UI action | Current CLI/API |
|---|---|
| Send requirement / run task | `forge run ...` (writes `runs` + `events` + `tool_calls`) |
| Approve edits | `forge run --ask` (approval prompt bound to tool + path) |
| Verification panel | `forge verify --level Ln`, recorded in `verification_results` |
| History | `forge runs` / snapshot `runs` |

Layout target (Conversation First + Execution Visibility + Human Control) stays as designed in TDD §21. Tasks/graph/approvals arrays stay empty until multi-task scheduling is implemented.
