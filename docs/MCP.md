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

Server configs are loaded lazily on first MCP tool call for each run. Settings → MCP 服务器 lists merged global/project stdio servers (including `enabled` state and source file), supports add/edit/delete (`/mcp/save`, `/mcp/delete`), enable/disable toggle (`/mcp/toggle`, `enabled` field in `mcp.json`, project overrides global), and a connection test (`/mcp/test` runs `initialize` + `tools/list` and reports tool names). Env values are never returned to the UI (`envKeys` only). An entry with `"enabled": false` overrides and disables a same-name server from the other file and may omit `command`; enabled entries still require `command`.

## Agent tools

- `mcp_list_tools { server? }` — initialize each server and list tools with descriptions and input schemas.
- `mcp_call { server, tool, arguments? }` — call a tool. Requires approval under the conversation's `ask` policy and is denied under `readonly`; `isError: true` results surface as `MCP_TOOL_ERROR`.
- `mcp_list_resources { server? }` — list resources; servers returning method-not-found are skipped.
- `mcp_read_resource { server, uri }` — read a resource (text returned; binary blobs summarized).

Outputs are capped at 16k characters with `truncated: true` in metadata. Child processes are killed when the run gateway is dropped.
