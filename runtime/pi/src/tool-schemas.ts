import { Type } from "typebox";
import { CONTEXT_TOOL_SCHEMAS } from "./context-tools.js";
import { mergeCustomToolSchemasInto, type ToolSchema } from "./custom-tools.js";

// Only tools Rust allows are exposed to Pi.
const TOOL_SCHEMAS: Record<string, ToolSchema> = {
  read_file: {
    description:
      "Read a UTF-8 text file inside the workspace. Returns the file content followed by a `[metadata]` JSON line whose `sha256` field is the whole-file BLAKE3 digest; pass that exact value as expected_hash to write_file/edit_file, never compute hashes with shell commands. Files longer than 500 lines return the first 500 lines with truncated=true and nextOffset; output is also capped at 16000 characters (minified single-line files stop early with charCapped=true). Repeating an identical read of an unchanged range returns a short dedup notice (pass force=true to get the content again). For minified JSON/prefer query_json; for large code prefer get_file_outline/read_symbols.",
    parameters: Type.Object({
      path: Type.String({ description: "Path relative to the workspace root" }),
      offset: Type.Optional(Type.Number({ description: "1-based first line to return (optional)" })),
      limit: Type.Optional(Type.Number({ description: "Maximum number of lines to return (optional)" })),
      force: Type.Optional(Type.Boolean({ description: "Return content even if this exact range was already read unchanged" })),
    }),
  },
  inspect_file: {
    description:
      "Inspect a file's shape without dumping its contents: bytes, line count, language, BLAKE3 sha256, minified-line detection, top-level symbols and suggested next tool. Use before reading a large or unfamiliar file.",
    parameters: Type.Object({ path: Type.String({ description: "Path relative to the workspace root" }) }),
  },
  read_files: {
    description:
      "Batch-read up to 10 files in one call. Each path may specify offset/limit. Prefer this over separate read_file calls when you know several files you need.",
    parameters: Type.Object({
      paths: Type.Array(
        Type.Object({
          path: Type.String(),
          offset: Type.Optional(Type.Number()),
          limit: Type.Optional(Type.Number()),
        }),
      ),
    }),
  },
  read_ranges: {
    description:
      "Read specific line ranges from one or more files in a single call (up to 20 ranges). Output includes line numbers and whole-file sha256 metadata for editing.",
    parameters: Type.Object({
      ranges: Type.Array(
        Type.Object({
          path: Type.String(),
          start_line: Type.Number({ description: "1-based first line" }),
          end_line: Type.Number({ description: "1-based last line, inclusive" }),
        }),
      ),
    }),
  },
  query_json: {
    description:
      "Query a JSON file without loading it into context. Returns structure summary plus matching entries (pointer + compact value preview). Use `query` to search keys/scalars case-insensitively, or `pointer` to fetch a JSON pointer. Essential for large/minified data files.",
    parameters: Type.Object({
      path: Type.String(),
      query: Type.Optional(Type.String({ description: "Case-insensitive substring to match keys or scalar values" })),
      pointer: Type.Optional(Type.String({ description: "RFC 6901 JSON pointer to fetch directly, e.g. /cities/0" })),
      limit: Type.Optional(Type.Number({ description: "Maximum matches to return (default 20, max 100)" })),
    }),
  },
  get_file_outline: {
    description: "Return a file's top-level symbols (functions, structs, classes, components, etc.) with line numbers, without the file body.",
    parameters: Type.Object({
      path: Type.String(),
      max_symbols: Type.Optional(Type.Number({ description: "Maximum symbols to return (default 100)" })),
    }),
  },
  read_symbols: {
    description:
      "Read one or more named symbol definitions from a file (e.g. function/struct/class bodies) instead of reading the whole file. Returns line-numbered definitions and the file sha256 metadata.",
    parameters: Type.Object({
      path: Type.String(),
      symbols: Type.Array(Type.String({ description: "Symbol name(s)" })),
    }),
  },
  get_public_api: {
    description: "Return public/exported declarations (signatures only) for a source file or directory, without implementation bodies.",
    parameters: Type.Object({
      path: Type.String({ description: "File or directory relative to workspace root" }),
    }),
  },
  read_reference: {
    description:
      "Read a declared read-only reference source (e.g. legacy source code) by reference id from .agent/project.toml. Pass path relative to the reference to read a file, or omit path to list its contents.",
    parameters: Type.Object({
      id: Type.String({ description: "Reference id from [[references]]" }),
      path: Type.Optional(Type.String({ description: "Optional path inside the reference" })),
      offset: Type.Optional(Type.Number()),
      limit: Type.Optional(Type.Number()),
    }),
  },
  codegraph_context: {
    description:
      "Query the local CodeGraph for a symbol and get its definition excerpt, signature, consumers/callers, tests, imports and related symbols in one call. Prefer this over repeated search_code + read_file loops when exploring code structure.",
    parameters: Type.Object({
      symbol: Type.String({ description: "Symbol name to look up" }),
      path: Type.Optional(Type.String({ description: "Workspace-relative definition file for same-name symbols" })),
      line: Type.Optional(Type.Integer({ minimum: 1, description: "Definition line inside path (1-based)" })),
      depth: Type.Optional(Type.Number({ description: "Neighborhood depth (1-4, default 2)" })),
      include: Type.Optional(Type.Array(Type.String(), { description: "Optional sections to include (informational)" })),
      max_tokens: Type.Optional(Type.Number({ description: "Optional budget for the definition excerpt" })),
    }),
  },
  codegraph_impact: {
    description:
      "Return an impact report for a symbol: files that transitively reference it (with distance), related tests and whether the list was truncated.",
    parameters: Type.Object({
      symbol: Type.String({ description: "Symbol name to analyze" }),
      path: Type.Optional(Type.String({ description: "Workspace-relative definition file for same-name symbols" })),
      line: Type.Optional(Type.Integer({ minimum: 1, description: "Definition line inside path (1-based)" })),
      depth: Type.Optional(Type.Number({ description: "Traversal depth (1-4, default 2)" })),
    }),
  },
  engineering_context: {
    description:
      "High-level Engineering Graph context tool: resolve one or more symbols (or files) and return bounded definitions, signatures, consumers, imports, tests and related symbols plus query metadata (freshness, providers, limitations) in one call. Prefer over repeated search_code + read_file loops.",
    parameters: Type.Object({
      symbols: Type.Optional(Type.Array(Type.String(), { description: "Symbol names to resolve" })),
      files: Type.Optional(Type.Array(Type.String(), { description: "Optional file paths; their top symbols are resolved" })),
      include: Type.Optional(Type.Array(Type.String(), { description: "Requested sections (informational for the local provider)" })),
      objective: Type.Optional(Type.String({ description: "Short task objective echoed in the result" })),
      depth: Type.Optional(Type.Number({ description: "Neighborhood depth (1-4, default 2)" })),
      max_tokens: Type.Optional(Type.Number({ description: "Total token budget split across requested symbols" })),
    }),
  },
  replace_symbol_body: {
    description:
      "Replace the brace-delimited body of a named function/class/struct/etc in a source file, keeping its signature. Requires the file's current BLAKE3 sha256 from read_file as expected_hash; the new body must have balanced braces. Prefer over large whole-file rewrites for focused edits.",
    parameters: Type.Object({
      path: Type.String({ description: "File path relative to workspace root" }),
      symbol: Type.String({ description: "Symbol name or stable_key (e.g. src/orders.ts::function::OrdersSheet)" }),
      body: Type.String({ description: "New body text (the content between the outer braces)" }),
      expected_hash: Type.String({ description: "Current whole-file BLAKE3 sha256 from read_file metadata" }),
    }),
  },
  list_files: {
    description: "List workspace source files (skips .git, node_modules, target, dist, .build, .swiftpm, caches and binary/media assets).",
    parameters: Type.Object({
      path: Type.Optional(Type.String({ description: "Optional subdirectory relative to workspace root" })),
    }),
  },
  search_code: {
    description: "Search text workspace files for a substring or `|`/`\\|`-separated alternatives, returning path:line matches.",
    parameters: Type.Object({
      query: Type.String({ description: "Substring to search for, or alternatives separated by |" }),
      path: Type.Optional(Type.String({ description: "Optional subdirectory relative to workspace root" })),
    }),
  },
  write_file: {
    description:
      "Create or overwrite a workspace file. Overwriting an existing file requires expected_hash: pass the exact `sha256` metadata value returned by read_file (BLAKE3); a mismatch returns EDIT_CONFLICT.",
    parameters: Type.Object({
      path: Type.String({ description: "Path relative to the workspace root" }),
      content: Type.String({ description: "Full new file content" }),
      expected_hash: Type.Optional(
        Type.String({ description: "Exact `sha256` metadata value from read_file (BLAKE3) when overwriting an existing file" }),
      ),
    }),
  },
  edit_file: {
    description:
      "Apply exact-text replacements to an existing workspace file. Requires expected_hash: pass the exact `sha256` metadata value returned by read_file (BLAKE3); a mismatch returns EDIT_CONFLICT.",
    parameters: Type.Object({
      path: Type.String({ description: "Path relative to the workspace root" }),
      expected_hash: Type.String({ description: "Exact `sha256` metadata value from read_file (BLAKE3)" }),
      edits: Type.Array(
        Type.Object({
          old_text: Type.String({ description: "Exact text to replace (first occurrence)" }),
          new_text: Type.String({ description: "Replacement text" }),
        }),
      ),
    }),
  },
  run_command: {
    description:
      "Run a project command (program + args, no shell string) inside the workspace with a timeout. Use for builds/tests/git read commands; never use it to modify source files (no python/sed heredocs, redirection or tee) — use edit_file/write_file so write scope, conflict checks and the edit journal apply.",
    parameters: Type.Object({
      program: Type.String({ description: "Executable to run" }),
      args: Type.Optional(Type.Array(Type.String(), { description: "Argument list" })),
      cwd: Type.Optional(Type.String({ description: "Working directory relative to workspace root" })),
      timeout_seconds: Type.Optional(Type.Number({ description: "Timeout in seconds (1-600, default 60)" })),
    }),
  },
  get_project_info: {
    description: "Return project root, name, and detected manifest markers.",
    parameters: Type.Object({}),
  },
  submit_plan: {
    description:
      "Submit a structured plan proposal. All fields are camelCase; extra fields are rejected. Rust validates and persists the accepted plan.",
    parameters: Type.Object({
      objective: Type.String(),
      acceptanceCriteria: Type.Array(Type.Object({ id: Type.String(), description: Type.String() })),
      tasks: Type.Array(
        Type.Object({
          localId: Type.String(),
          objective: Type.String(),
          dependsOn: Type.Array(Type.String()),
          skills: Type.Array(Type.String()),
          kind: Type.Optional(Type.String({ description: "explore|analyze|specify|design|implement|test|verify|review|integrate|audit" })),
          resources: Type.Optional(Type.Array(Type.String({ description: "Exclusive resource keys, e.g. heavy_build, light_tests, llm_sessions, worktrees, integration_tests" }))),
          writeScope: Type.Array(Type.String()),
          acceptanceIds: Type.Array(Type.String()),
        }),
      ),
    }),
  },
  submit_result: {
    description: "Submit a structured terminal result (status completed|blocked|failed, summary, optional evidence).",
    parameters: Type.Object({
      status: Type.String(),
      summary: Type.String(),
      evidence: Type.Optional(Type.Any()),
    }),
  },
  ask_user: {
    description:
      "Ask the user a concise clarification question when a decision or missing requirement would change the implementation and cannot be resolved from the code. Provide 2-6 short options when the answer is one of a few choices; set allowFreeText=false only if free-form answers are unacceptable. Use this instead of guessing or stalling.",
    parameters: Type.Object({
      question: Type.String(),
      options: Type.Optional(Type.Array(Type.String())),
      allowFreeText: Type.Optional(Type.Boolean()),
    }),
  },
  mcp_list_tools: {
    description:
      "List tools exposed by configured MCP servers (project .mcp.json mcpServers or Forge data-dir mcp.json, stdio command/args/env). Optionally filter by server. Use mcp_call to invoke a discovered tool.",
    parameters: Type.Object({
      server: Type.Optional(Type.String({ description: "MCP server name (optional; omit to list all)" })),
    }),
  },
  mcp_call: {
    description:
      "Call a tool on a configured MCP server. Pass the server name, tool name and an arguments object matching the schema returned by mcp_list_tools. May require user approval depending on the conversation policy.",
    parameters: Type.Object({
      server: Type.String(),
      tool: Type.String(),
      arguments: Type.Optional(Type.Record(Type.String(), Type.Any())),
    }),
  },
  mcp_list_resources: {
    description:
      "List resources exposed by configured MCP servers (optional server filter). Servers without resource support are skipped.",
    parameters: Type.Object({
      server: Type.Optional(Type.String({ description: "MCP server name (optional; omit to list all)" })),
    }),
  },
  mcp_read_resource: {
    description:
      "Read a resource by URI from an MCP server (use mcp_list_resources to discover URIs). Text resources are returned; binary blobs are summarized.",
    parameters: Type.Object({
      server: Type.String(),
      uri: Type.String(),
    }),
  },
  web_search: {
    description:
      "Search the web for up-to-date information (DuckDuckGo Instant Answer). Returns titles, URLs and snippets. Requires approval under the ask policy and is denied in readonly or strict sandbox mode.",
    parameters: Type.Object({
      query: Type.String({ description: "Search query (max 300 chars)" }),
      max_results: Type.Optional(Type.Number({ description: "Maximum results (1-10, default 6)" })),
    }),
  },
  screenshot: {
    description:
      "Capture a screenshot on this macOS host into a workspace PNG file and return it inline as an image for visual verification. Requires approval under the ask policy and is denied in readonly mode. Use window_id to capture one window.",
    parameters: Type.Object({
      path: Type.Optional(Type.String({ description: "Workspace-relative .png output path (default .forge/screenshots/screenshot-<timestamp>.png)" })),
      window_id: Type.Optional(Type.Number({ description: "Optional CGWindowID to capture a single window" })),
    }),
  },
  memory_search: {
    description:
      "Search project memory (knowledge items and engineering experiences) by keywords. Returns matching entries as `[memory #id] (type) title: content`. Use it when a rule you need is not inlined in the prompt context.",
    parameters: Type.Object({
      query: Type.String({ description: "Keywords describing the topic or rule to find" }),
      kind: Type.Optional(Type.String({ description: "Filter: knowledge | experience | all (default all)" })),
      limit: Type.Optional(Type.Number({ description: "Maximum results (1-20, default 8)" })),
    }),
  },
  memory_get: {
    description:
      "Read one project memory entry in full by its id or unique #id prefix (from memory_search or an inline [memory #id] tag).",
    parameters: Type.Object({
      id: Type.String({ description: "Memory id or unique prefix (at least 4 characters)" }),
    }),
  },
  team_publish: {
    description:
      "Publish a short note (finding, decision, blocker) to the other tasks in this team run. Use it to share information they need.",
    parameters: Type.Object({
      message: Type.String({ description: "Note text to share with other tasks" }),
      key: Type.Optional(Type.String({ description: "Optional topic key, e.g. contract or blocker" })),
      priority: Type.Optional(Type.Number({ description: "Optional priority (higher is more important)" })),
    }),
  },
  team_inbox: {
    description: "Read notes published by other tasks in this team run.",
    parameters: Type.Object({
      limit: Type.Optional(Type.Number({ description: "Maximum notes (1-200, default 50)" })),
      include_consumed: Type.Optional(Type.Boolean({ description: "Include consumed notes (default false)" })),
    }),
  },
  ...CONTEXT_TOOL_SCHEMAS,
};
/** Merge plugin-provided custom tool schemas into the builtin schema map. */
export function mergeCustomToolSchemas(customTools: unknown): Record<string, ToolSchema> {
  return mergeCustomToolSchemasInto(TOOL_SCHEMAS, customTools);
}
