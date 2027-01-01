import { Type } from "typebox";

/**
 * Context Mode tools: exposed only to sessions whose Rust allowlist includes them.
 * All execution/policy/indexing stays in the Rust ToolGateway.
 */
export const CONTEXT_TOOL_SCHEMAS = {
  ctx_execute: {
    description:
      "Context Mode: run a short shell, python or javascript script inside the workspace. Only what the script prints returns to context (bounded preview); the full output is indexed locally for ctx_search. Prefer this over dumping large files or logs into the conversation.",
    parameters: Type.Object({
      language: Type.String({ description: "shell | bash | zsh | python | javascript" }),
      code: Type.String({ description: "Script source to execute in the workspace root" }),
      timeout_seconds: Type.Optional(Type.Number({ description: "Timeout in seconds (1-600, default 60)" })),
      intent: Type.Optional(Type.String({ description: "Short label for the indexed output (helps ctx_search label filters)" })),
    }),
  },
  ctx_batch: {
    description:
      "Context Mode: run several shell commands, index all their combined output locally, and return only the parts matching your queries. Use instead of several large run_command outputs.",
    parameters: Type.Object({
      commands: Type.Array(Type.String(), { description: "Shell commands to execute sequentially in the workspace root" }),
      queries: Type.Array(Type.String(), { description: "Search terms to extract from the combined output" }),
      timeout_seconds: Type.Optional(Type.Number({ description: "Per-command timeout in seconds (1-600, default 60)" })),
    }),
  },
  ctx_index: {
    description:
      "Context Mode: index a workspace file (path), inline text, or a URL into the local per-workspace SQLite index without returning its content. Query it later with ctx_search.",
    parameters: Type.Object({
      path: Type.Optional(Type.String({ description: "Workspace-relative file path to index" })),
      text: Type.Optional(Type.String({ description: "Inline text to index (use label to name it)" })),
      url: Type.Optional(Type.String({ description: "http(s) URL to fetch and index as plain text" })),
      label: Type.Optional(Type.String({ description: "Source label shown in search results (default: path or 'text')" })),
      kind: Type.Optional(Type.String({ description: "Optional source kind (file/text/url/command/script)" })),
    }),
  },
  ctx_search: {
    description:
      "Context Mode: search indexed tool output, files and logs in this workspace. Returns the most relevant matching line snippets (BM25 word + trigram ranking) with source labels and line numbers; all terms must match within a chunk.",
    parameters: Type.Object({
      query: Type.String({ description: "Search terms separated by spaces (all must match)" }),
      label: Type.Optional(Type.String({ description: "Only search sources whose label contains this text (or exact source id)" })),
      limit: Type.Optional(Type.Number({ description: "Maximum matching chunks (1-20, default 6)" })),
    }),
  },
  ctx_stats: {
    description: "Context Mode: show indexed sources, chunk counts, bytes kept out of context and returned preview size for this workspace.",
    parameters: Type.Object({}),
  },
  ctx_resume: {
    description:
      "Context Mode: with no arguments, returns a bounded state block listing the latest indexed sources in this workspace; with source (id or label) returns that source's full indexed text. Use after context compaction to recover what was indexed.",
    parameters: Type.Object({
      source: Type.Optional(Type.String({ description: "Indexed source id or label to read back" })),
      seq: Type.Optional(Type.String({ description: "Alias for source (source id or label)" })),
    }),
  },
  ctx_doctor: {
    description: "Context Mode: health check for storage attachment, FTS5 word/trigram index integrity and index stats. Reports PASS/FAIL per check.",
    parameters: Type.Object({}),
  },
  ctx_purge: {
    description: "Context Mode: delete indexed context data in this workspace (one source by label/id, or all=true).",
    parameters: Type.Object({
      source: Type.Optional(Type.String({ description: "Source label or source id to delete" })),
      all: Type.Optional(Type.Boolean({ description: "Delete every indexed source in this workspace" })),
    }),
  },
};
