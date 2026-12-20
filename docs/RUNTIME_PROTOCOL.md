# Runtime Protocol (v1.0, current subset)

Transport: UTF-8 NDJSON, one JSON-RPC 2.0 message per line. stdout is protocol-only; stderr carries logs.

## Rust → Pi

| Method | Params | Result |
|---|---|---|
| `runtime.initialize` | `{protocolVersion, client, clientVersion}` | `{protocolVersion, runtime, sdkVersion, capabilities}` |
| `runtime.health` | `{}` | `{ok, sessions}` |
| `runtime.shutdown` | `{}` | `{ok}` then process exits |
| `models.list` | `{}` | `[{provider, id}]` |
| `session.create` | `{sessionId, workspaceId, cwd, systemPrompt, model?, skills?, tools}` | `{sessionId, model}` |
| `session.prompt` | `{sessionId, invocationId, message, images?: [{data, mimeType}]}` | `{accepted, invocationId}` (events follow; `images` are base64 image inputs) |
| `session.abort` | `{sessionId}` | `{}` |
| `session.close` | `{sessionId}` | `{closed}` |

## Pi → Rust

Request: `tool.execute {sessionId, invocationId, toolCallId, name, arguments}` → `{success, content: [{type:"text", text}], error?: {code, message}, metadata}`.

Notifications: `agent.started`, `agent.textDelta {sequence, text}`, `agent.toolStarted`, `agent.toolFinished`, `agent.usage {usage}`, `agent.completed`, `agent.failed {error}`, `agent.aborted`.

Tools exposed (allowlisted in `session.create.tools`): `read_file`, `list_files`, `search_code`, `write_file`, `edit_file`, `run_command`, `get_project_info`.

Persistence: `persistence.mode = "persistent"` uses Pi `SessionManager.create/continueRecent` in `directory`; `session.restore` forces restore from the recent session file. Rust stores the session file mapping in `agent_sessions`.

Deferred from the full design: `session.restore`, `session.compact`, `session.setModel`, `context.request`, `session.compacted`.

## Security notes

- Pi runs with an empty `ResourceLoader`: no extensions, skills, prompt templates, or project context files are discovered.
- Built-in Pi tools (`read`, `bash`, `edit`, `write`, …) are disabled by the `tools` allowlist; only Rust-approved custom tools are exposed.
- `read_file` canonicalizes paths and rejects anything outside the workspace root.
