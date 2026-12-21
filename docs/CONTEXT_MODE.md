# Context Mode

Context Mode keeps large tool output out of the model's context window. Full output, files and logs are indexed into a local per-workspace SQLite store; the model receives bounded previews and search hits instead, then queries the index with `ctx_search`.

It is implemented natively in Forge (Rust `ToolGateway` + Pi runtime tool schemas + desktop/CLI toggles), so it does not depend on a third-party agent plugin and all calls stay behind Forge's tool policy, path confinement, approval gate and audit trail.

## Enabling

- **Desktop UI**: enable **Context Mode** in 设置 → 通用 (`ui-settings.json`: `"contextMode": true`). It is a global setting applied to every new chat, team worker task and historical tool retry; the top bar shows a read-only `Context Mode` badge while active. `/run` and `/team/start` always read the global setting (per-request `contextMode` overrides are ignored).
- **CLI**:
  - `forge run --context-mode ...` (also defaults to the remembered `ui-settings.json` `contextMode` when the flag is omitted)
  - `forge team --context-mode --plan plan.json ...` (same remembered default)
- Off by default. Changing the toggle does not affect a run that is already executing.

When enabled, the session tool list is `TOOL_NAMES + CONTEXT_TOOL_NAMES` (driven by Rust; the Pi runtime allowlist includes the ctx schemas), and the system prompt appends `CONTEXT_MODE_INSTRUCTIONS`. No runtime protocol wire fields changed.

### Agent restrictions and scoped tasks

- **Restricted agents**: when a run/team member resolves an explicit tool list (agent revision / team template), Context Mode only appends tools the agent may use. `ctx_index`, `ctx_search` and `ctx_stats` are added to any restricted agent; `ctx_execute`, `ctx_batch` and `ctx_purge` are added only when the resolved tools include `run_command` (or the session uses the unrestricted default tool list).
- **Scoped team workers**: team workers always run with a write scope. They receive `ctx_index`, `ctx_search` and `ctx_stats` only; `ctx_execute`, `ctx_batch` and `ctx_purge` are not exposed, and the Rust gateway rejects them with `SCOPE_DENIED` if called directly. Use `run_command` (large output is indexed automatically), `ctx_index` and `ctx_search` instead.

## Tools

| Tool | Purpose |
|---|---|
| `ctx_execute` | Run a short `shell`/`sh`/`bash`/`zsh`, `python`, or `javascript` script in the workspace root. Only a bounded preview (first 6,000 B) returns; full stdout/stderr is indexed. Supports `timeout_seconds` (1–600) and `intent` (source label). Approval prompts include a flattened preview of the script (240 chars). |
| `ctx_batch` | Run up to 12 shell commands, index each command's stdout/stderr as its own source (`ctx_batch[n]: <command>`), and return only matches for up to 12 `queries`. Non-zero exits and timeouts are summarized in the result and `metadata.failures`; command text itself is not indexed as content. Policy/scope validation errors abort the batch. Approval prompts list a preview of all commands (240 chars). |
| `ctx_index` | Index a workspace file (`path`) or inline `text` with optional `label` / `kind`; returns only a compact acknowledgement. Files up to 20 MB. `..`, absolute paths, symlink escapes and `.git` paths are rejected. |
| `ctx_search` | Search indexed chunks; all whitespace-separated terms must match in one chunk. Optional `label` (source label contains or exact source id) and `limit` (1–20, default 6). Returns line-numbered snippets. |
| `ctx_stats` | Indexed source/chunk/byte totals vs. returned preview bytes and latest sources for the current workspace. |
| `ctx_purge` | Delete indexed sources in this workspace: `{"source":"label-or-id"}` or `{"all":true}`. Goes through `WritePolicy`/approval (`readonly` denies, `ask` prompts). A label delete removes only the newest matching source; pass the source id to target one unambiguously. |

All ctx tools return `STORE_ERROR` if Forge storage is not attached and `CONTEXT_MODE_DISABLED` when Context Mode is off.

## Automatic guards

- **Large full-file `read_file`**: when Context Mode is on, a `read_file` without `offset`/`limit` on a file over 16,384 bytes fails with code `CONTEXT_MODE` and names `ctx_index` / `ctx_execute` / ranged reads as the next step. Ranged reads (`offset`/`limit`, `read_ranges`) are unaffected.
- **Large `run_command` output**: combined stdout+stderr over 16,384 bytes is indexed automatically. The model receives a short tail preview (last 2,000 B per stream, max 4,000 B), the `[context-mode]` notice, and small `metadata.context` (`sourceId`, `label`, `chunks`, `bytes`); `stdout`/`stderr` are omitted from metadata in this path so the output is not duplicated into context. Query the full log with `ctx_search`.
- **Policy and approval**: `ctx_execute`, `ctx_batch` and `ctx_purge` go through the same `WritePolicy` / approval gate as `run_command` (`readonly` denies, `ask` prompts). `ctx_index`/`ctx_search`/`ctx_stats` are read-only operations and remain available under `readonly`. `ctx_index` uses the workspace path confinement (`..`, absolute paths, symlink escapes and `.git` are rejected).
- **Index bounds**: `ctx_index` accepts files up to 20 MB; stored text is chunked on line boundaries (~4,000 B per chunk, keeping 1-based start line numbers for snippets). Returned tool text is capped at 8,000 B.

## Storage

Migration `0022_context_mode` adds:

- `context_sources(id, scope, label, kind, bytes, chunks, returned_bytes, created_at)`
- `context_chunks(id, source_id, scope, chunk_index, start_line, content, created_at)`

`scope` is the canonical project root by default (worktree-isolated team tasks and `forge run --worktree` both scope to the project root so the index is shared and not orphaned), so the index is shared by all tasks/runs in that project and survives task deletion (delete task does not purge context data). Search uses SQLite `instr(lower(content), lower(?))` — substring matching works for CJK and punctuation without escaping; ASCII is case-insensitive (SQLite `lower()` limitation for non-ASCII). Clearing happens only through `ctx_purge`.

**Data visibility**: because the index is workspace-scoped, any session in the same workspace (including a read-only run that can call `ctx_search`) can read content indexed by earlier runs, even if the source file or log was later deleted. Do not index secrets; use `ctx_purge` to clear the workspace index.

## Limitations

- Search scans chunks in the workspace scope (fine for local logs/files; upgrade path is an FTS5 trigram index if it grows very large). Very long single lines split at chunk boundaries without overlap, so a search term straddling the 4,000 B boundary can be missed.
- Context Mode indexes tool output on the Forge side; it does not compress the conversation itself.
- Team planning calls in the desktop UI stay in normal mode; team worker tasks honor Context Mode.
- `read_symbols` / `query_json` and other structured tools are not additionally capped by the 16 KB read guard (they already return bounded summaries/previews).
- Live tool rows only show output after the run finishes (existing runtime behavior).
