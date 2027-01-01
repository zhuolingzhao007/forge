# Runtime Protocol (v1.0, current subset)

Transport: UTF-8 NDJSON, one JSON-RPC 2.0 message per line. stdout is protocol-only; stderr carries logs.

## Rust → Pi

| Method | Params | Result |
|---|---|---|
| `runtime.initialize` | `{protocolVersion, client, clientVersion}` | `{protocolVersion, runtime, sdkVersion, capabilities}` |
| `runtime.health` | `{}` | `{ok, sessions}` |
| `runtime.shutdown` | `{}` | `{ok}` then process exits |
| `models.list` | `{}` | `[{provider, id}]` |
| `session.create` | `{sessionId, workspaceId, cwd, systemPrompt, model?, thinkingLevel?, skills?, tools}` | `{sessionId, model}` |
| `session.prompt` | `{sessionId, invocationId, message, images?: [{data, mimeType}]}` | `{accepted, invocationId}` (events follow; `images` are base64 image inputs) |
| `session.steer` | `{sessionId, message}` | `{steered: true}` (injects a user instruction into a currently streaming session via Pi `session.steer`; events keep the active `invocationId`) |
| `session.abort` | `{sessionId}` | `{}` |
| `session.compact` | `{sessionId, customInstructions?}` | `{summary, firstKeptEntryId, tokensBefore, contextUsage}` (summarizes older history via Pi compaction; session must be idle) |
| `session.close` | `{sessionId}` | `{closed}` |

## Pi → Rust

Request: `tool.execute {sessionId, invocationId, toolCallId, name, arguments}` → `{success, content: [{type:"text", text} | {type:"image", text:"", data:<base64>, mimeType}], error?: {code, message}, metadata}`. Image parts are passed through to Pi as image content (used by `screenshot`); text metadata behavior is unchanged. Pi exposes `details` to the UI only, so non-empty `metadata` is also appended to the model-visible text as a `\n\n[metadata] {...}` line (e.g. `read_file`'s BLAKE3 `sha256`).

Notifications: `agent.started`, `agent.textDelta {sequence, text}`, `agent.thinkingDelta {sequence, text}`, `agent.toolStarted`, `agent.toolFinished`, `agent.usage {usage?, timing, contextUsage?}`, `agent.compactionStart {reason}`, `agent.compactionEnd {reason, result, aborted, willRetry, errorMessage, contextUsage}`, `agent.retryStart {attempt, maxAttempts, delayMs, errorMessage}`, `agent.retryEnd {success, attempt, finalError}`, `agent.completed`, `agent.failed {error}`, `agent.aborted`. `contextUsage` mirrors Pi `getContextUsage()`: `{tokens, contextWindow, percent}` (tokens/percent are `null` right after compaction until the next model response). Pi's built-in auto-compaction uses its default settings (enabled, reserve 16384 tokens, keep recent ~20000 tokens) and also recovers from context-overflow errors by compacting and retrying once.

`agent.usage.timing` carries exact per-request metrics when available: `requestId`, `model {provider, id} | null`, `startedAt` (epoch ms), `firstTokenMs | null`, `generationMs | null`, `totalMs`, `stopReason | null`, `toolCallCount`, `inputTokens | null`, `outputTokens | null`, `cacheReadTokens | null`, `cacheWriteTokens | null`, `reasoningTokens | null`, and `outputBreakdown {toolCallTokens, codeTokens, explanationTokens, otherTokens}` (estimated chars/4). Timing starts at the SDK `message_start` event and first token at the first content delta; fields the SDK does not expose stay `null` rather than being fabricated.

Idle timeout: if an invocation produces no session events while no tool is executing for 180 s (override with `FORGE_PI_IDLE_TIMEOUT_MS`), Pi aborts the SDK request and emits `agent.failed` with an idle-timeout error. Tool execution pauses the timer; `run_command` has its own timeout.

Tools exposed (allowlisted in `session.create.tools`): `read_file`, `inspect_file`, `read_files`, `read_ranges`, `query_json`, `get_file_outline`, `read_symbols`, `get_public_api`, `read_reference`, `codegraph_context`, `codegraph_impact`, `engineering_context`, `replace_symbol_body`, `list_files`, `search_code`, `write_file`, `edit_file`, `run_command`, `get_project_info`, `submit_plan`, `submit_result`, `ask_user`, `web_search`, `screenshot`, `mcp_list_tools`, `mcp_call`, `mcp_list_resources`, `mcp_read_resource`, `memory_search`, `memory_get`, `team_publish`, `team_inbox`.

Source tools:
- `inspect_file {path}` — metadata/shape only (bytes, lines, language, BLAKE3, minified flag, top-level symbols, suggested next tool).
- `read_files {paths: [{path, offset?, limit?}]}` — up to 10 files, per-file and total output caps.
- `read_ranges {ranges: [{path, start_line, end_line}]}` — up to 20 line-numbered ranges.
- `query_json {path, query?, pointer?, limit?}` — case-insensitive key/scalar search or JSON pointer with compact previews.
- `get_file_outline {path, max_symbols?}`, `read_symbols {path, symbols[]}`, `get_public_api {path}`.
- `read_reference {id, path?, offset?, limit?}` — declared read-only reference sources only.
- `codegraph_context {symbol, path?, line?, depth?, include?, max_tokens?}` returns a definition excerpt, signature, consumers, imports, related symbols and tests. `codegraph_impact {symbol, path?, line?, depth?}` returns affected files, distances and tests. A workspace-relative path narrows a name to that file. For multiple definitions within a file, include its 1-based definition line. Supplying a line requires a path. Refresh the location when a selection becomes stale.
- Rust injects the current workspace provider via `ToolGateway::with_codegraph`. Main workspace calls follow the selected built-in or external CodeGraph engine. Mission slots query their leased directories. Built-in edges are inferred from identifiers. The desktop uses a separate, user-triggered model turn for architecture analysis and returns an editable draft. [Project lifecycle](PROJECT_INITIALIZATION.md)
- `engineering_context {symbols?, files?, include?, objective?, depth?, max_tokens?}` — high-level Engineering Graph tool: resolves multiple symbols (or files' top symbols), splits the token budget across them, and returns `{metadata: {providers, freshness, incomplete_reasons}, results: [GraphContext], symbols_not_found, truncated}`. Missing symbols are reported instead of failing the request; provider limitations are stated explicitly in `incomplete_reasons`.
- `replace_symbol_body {path, symbol, body, expected_hash}` — semantic body replacement for brace-delimited declarations (Rust/TS/JS/Swift/Go/Kotlin/Java/C); requires the current whole-file BLAKE3 `sha256`; keeps the signature, verifies balanced braces, and uses the same write scope/protected path/approval/edit journal as `edit_file`.
- `memory_search {query, kind?, limit?}` / `memory_get {id}` — read-only project memory lookup (knowledge items + engineering experiences; `id` accepts a unique prefix of at least 4 chars, e.g. the `[memory #abcd1234]` tag inlined in the prompt). Results carry ids and are recorded as `memory.cited` events on the run (for the Memory page's citation counter).
- `team_publish {message, key?, priority?}` / `team_inbox {limit?, include_consumed?}` — team-run notes on the per-run mailbox channel (`team:<run_id>`); enabled only on gateways configured with a team channel (team workers), and `team_inbox` hides the caller's own notes.

`read_file` / `read_reference` deduplicate identical, unchanged reads within a session (a short `[unchanged read]` notice carrying the whole-file `sha256`); pass `force: true` to re-read the text. `read_file` metadata includes BLAKE3 `sha256`; edits require that exact `expected_hash`.

Context Mode (opt-in): when Rust requests `ctx_execute`, `ctx_batch`, `ctx_index`, `ctx_search`, `ctx_stats`, `ctx_purge`, the Pi runtime exposes matching schemas from the same `TOOL_SCHEMAS` allowlist and forwards them over the existing `tool.execute` bridge; no wire format changed. All policy, approval, indexing and search live in Rust (`crates/forge-tools/src/tools_context.rs`, `forge-store` migration `0022`); see `docs/CONTEXT_MODE.md`.

Persistence: `persistence.mode = "persistent"` uses Pi `SessionManager.create/continueRecent` in `directory`; `session.restore` forces restore from the recent session file. Rust stores the session file mapping in `agent_sessions`. The Mission runner can reuse warm Pi sessions for compatible worker retries.

Reasoning effort: optional `session.create.thinkingLevel` accepts `off | minimal | low | medium | high | xhigh` (any other value is rejected with JSON-RPC `-32602`). When omitted Pi uses its default `medium`; Pi clamps the requested level to the model's `thinkingLevelMap`/capabilities. Desktop chat passes the per-conversation choice from `/run {thinkingLevel}` (defaulting to `ui-settings.json` `thinkingLevel`); Mission planner and workers resolve their profiles through the desktop settings.

Deferred from the full design: `session.restore` over RPC, `session.setModel`, `context.request`.

## Security notes

- Pi runs with an empty `ResourceLoader`: no extensions, skills, prompt templates, or project context files are discovered.
- Built-in Pi tools (`read`, `bash`, `edit`, `write`, …) are disabled by the `tools` allowlist; only Rust-approved custom tools are exposed.
- `read_file` canonicalizes paths and rejects anything outside the workspace root. Output is chunked at 500 lines and capped at 16000 characters (`charCapped`, `nextOffset`) to keep minified data files from flooding the model context.
- Reference sources declared in `.agent/project.toml` are read-only: `write_file`/`edit_file` reject paths inside them, and worktrees get symlinks to the declared reference paths instead of arbitrary ignored-file copies.
- `run_command` validates deterministic argument constraints, refuses shared-toolchain-cache mutations, acquires host/workspace resource leases, and runs under the process supervisor (process group timeout kill + journaled identity).
