# NSH UI Contract

The NSH desktop app lives in `apps/desktop/ui`. Its state modules use `src/api.ts` to send JSON through `ForgeApi.request` to the embedded Rust services. The CLI and desktop share the SQLite store (`$FORGE_DATA_DIR`, default `~/.forge`). See [Extending the desktop](ARCHITECTURE.md#extending-the-desktop) for the page and route entry points.

## Snapshot

`forge snapshot [--workspace DIR] [--data-dir DIR] --json` prints JSON matching the UI view-model subset currently backed by SQLite:

```json
{
  "sequence": 42,
  "projects": [{ "id": "...", "name": "demo", "root": "/path", "updatedAt": 0 }],
  "runs": [{ "id": "...", "projectId": "...", "request": "...", "strategy": "focused",
             "status": "completed", "risk": "low", "baseRevision": "abc", "createdAt": 0, "updatedAt": 0 }]
}
```

`sequence` is the last durable event sequence. The desktop loads `/bootstrap` on startup and polls `/live` while runs are active.

## Interaction mapping

| UI action | Desktop route | CLI |
|---|---|---|
| Run task | `/run` | `forge run ...` |
| Approve edits | `/approve` | `forge run --ask` |
| Verification panel | `/verify` | `forge verify --level Ln` |
| History | `/bootstrap` and `/events` | `forge runs` and `forge snapshot` |
