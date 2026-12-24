# MCP (Model Context Protocol)

Forge includes a lightweight stdio MCP client in `crates/forge-tools/src/mcp.rs`.

## Configuration

MCP servers are read from two optional JSON files (project overrides global by server name):

- `<project root>/.mcp.json`
- `<FORGE_DATA_DIR>/mcp.json` (default `~/.forge/mcp.json`)

Format (stdio transport only; `command` is executed directly, never through a shell):

```json
{
  "mcpServers": {
    "fs": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-filesystem", "."],
      "env": { "KEY": "VALUE" },
      "enabled": true
    }
  }
}
```

Both files are loaded for every runtime gateway: desktop chat, Mission workers/planners/reviewers, tool retry, `forge run` and `forge team` (`with_mcp_dir` points at `<FORGE_DATA_DIR>`). Configs are reloaded when either file's contents change (cached server processes are restarted on change), and failed server spawns are retried on the next call instead of caching the failure forever.

Settings → MCP 服务器 (also reachable from the sidebar bottom `MCP` button) lists merged global/project stdio servers (including `enabled` state and source file) and supports:

- Add/edit/delete (`/mcp/save`, `/mcp/delete`) and enable/disable toggle (`/mcp/toggle`, `enabled` field in `mcp.json`, project overrides global).
- Connection test (`/mcp/test` runs `initialize` + `tools/list` and reports tool names), both for saved servers and directly inside the add/edit form before saving (form test reuses saved `env` when the env box is left blank on edit).
- JSON import (`/mcp/import`, `import_mcp_servers`): paste Claude Desktop / Cursor style `{"mcpServers": {...}}` or a bare `{name: spec}` map, choose global or project scope and whether to overwrite existing names (default off — same-name servers are skipped). All entries are validated and written atomically in a single file write; HTTP/SSE `url`-only servers are rejected with an explicit stdio-only message. Non-server top-level keys in the target file are preserved.

Env values are never returned to the UI (`envKeys` only). An entry with `"enabled": false` overrides and disables a same-name server from the other file and may omit `command`; enabled entries still require `command`.

## Agent tools

- `mcp_list_tools { server? }` — initialize each server and list tools with descriptions and input schemas.
- `mcp_call { server, tool, arguments? }` — call a tool. Requires approval under the conversation's `ask` policy and is denied under `readonly`; `isError: true` results surface as `MCP_TOOL_ERROR`.
- `mcp_list_resources { server? }` — list resources; servers returning method-not-found are skipped.
- `mcp_read_resource { server, uri }` — read a resource (text returned; binary blobs summarized).

Outputs are capped at 16k characters with `truncated: true` in metadata. Child processes are killed when the run gateway is dropped.

Agent presets whose manifest lists explicit `tools` still receive read-only `mcp_list_tools` / `mcp_list_resources` / `mcp_read_resource` (like `memory_search` / `memory_get`); `mcp_call` is also kept when the resolved toolset includes write/exec tools (`edit_file`, `write_file`, `run_command`, `replace_symbol_body`). Calling `mcp_call` still enforces `ToolGateway` policy (`ask` approval, `readonly` denial).
