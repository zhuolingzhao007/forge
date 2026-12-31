import type { UiTool } from "../types";
import { parseDiffLines } from "./diff";
import { t, msgKey, type MessageKey } from "../i18n";

export type ToolKind = "edit" | "command" | "read" | "search" | "context" | "plan" | "other";

const TOOL_KINDS: Record<string, ToolKind> = {
  write_file: "edit",
  edit_file: "edit",
  replace_symbol_body: "edit",
  run_command: "command",
  ctx_execute: "command",
  ctx_batch: "command",
  search_code: "search",
  ctx_search: "search",
  read_file: "read",
  read_files: "read",
  read_ranges: "read",
  inspect_file: "read",
  read_reference: "read",
  read_symbols: "read",
  get_file_outline: "read",
  get_public_api: "read",
  query_json: "read",
  list_files: "read",
  codegraph_context: "read",
  codegraph_impact: "read",
  engineering_context: "read",
  ctx_index: "context",
  ctx_stats: "context",
  ctx_purge: "context",
  submit_plan: "plan",
  submit_result: "plan",
  get_project_info: "plan",
};

const KIND_META: Record<ToolKind, { label: MessageKey; icon: string }> = {
  edit: { label: msgKey("action.editLabel"), icon: "square-pen" },
  command: { label: msgKey("action.run"), icon: "terminal" },
  read: { label: msgKey("common.read"), icon: "file" },
  search: { label: msgKey("action.search"), icon: "search" },
  context: { label: msgKey("common.index"), icon: "database" },
  plan: { label: msgKey("common.plan"), icon: "list" },
  other: { label: msgKey("common.other"), icon: "terminal" },
};

const TOOL_ACTIONS: Record<string, MessageKey> = {
  read_file: msgKey("common.read"),
  read_files: msgKey("common.read"),
  read_ranges: msgKey("graph.readRanges"),
  inspect_file: msgKey("common.read"),
  read_reference: msgKey("common.reference"),
  read_symbols: msgKey("action.readSymbols"),
  get_file_outline: msgKey("common.outline"),
  get_public_api: msgKey("common.publicApi"),
  query_json: msgKey("action.query"),
  list_files: msgKey("action.browse"),
  search_code: msgKey("action.search"),
  write_file: msgKey("common.write"),
  edit_file: msgKey("action.editTitle"),
  replace_symbol_body: msgKey("action.replaceSymbol"),
  run_command: msgKey("action.run"),
  ctx_execute: msgKey("action.run"),
  ctx_batch: msgKey("action.batchRun"),
  ctx_index: msgKey("common.index"),
  ctx_search: msgKey("settings.searchIndex"),
  ctx_stats: msgKey("settings.indexStats"),
  ctx_purge: msgKey("action.purgeIndex"),
  submit_plan: msgKey("action.submitPlan"),
  submit_result: msgKey("action.submitResult"),
  get_project_info: msgKey("project.infoTitle"),
  codegraph_context: msgKey("graph.title"),
  codegraph_impact: msgKey("common.impactAnalysis"),
  engineering_context: msgKey("mission.engineeringContext"),
};

const GROUP_ORDER: ToolKind[] = ["edit", "command", "search", "read", "context", "plan", "other"];

export function toolKind(name: string): ToolKind {
  return TOOL_KINDS[name] || "other";
}

export function kindMeta(kind: ToolKind): { label: string; icon: string } {
  const meta = KIND_META[kind];
  return { ...meta, label: t(meta.label) };
}

export function toolAction(name: string): string {
  return TOOL_ACTIONS[name] ? t(TOOL_ACTIONS[name]) : name;
}

/** Primary subject of a tool call: the arg summary minus the edit-count suffix. */
export function shortSubject(arg: string, max = 72): string {
  const subject = (arg || "").replace(/ · \d+ edits?$/, "").trim();
  if (subject.length <= max) return subject;
  return subject.slice(0, max - 1) + "…";
}

export function diffStats(diff: string): { add: number; del: number } {
  let add = 0;
  let del = 0;
  for (const line of parseDiffLines(diff)) {
    if (line.kind === "add") add += 1;
    else if (line.kind === "del") del += 1;
  }
  return { add, del };
}

/** One-line result note for a finished tool: +/− for edits, line count for reads, last output line for commands. */
export function toolNote(tool: UiTool): string {
  if (tool.error) return tool.error.split("\n")[0];
  if (tool.diff) {
    const stats = diffStats(tool.diff);
    return "+" + stats.add + " −" + stats.del;
  }
  const output = (tool.output || "").trim();
  if (!output) return "";
  if (toolKind(tool.name) === "read") return t("common.linesCount", { n: output.split("\n").length });
  const lines = output.split("\n").filter((line) => line.trim() !== "");
  const last = lines[lines.length - 1] || "";
  return last.length > 72 ? last.slice(0, 71) + "…" : last;
}

export type ToolGroup = { kind: ToolKind; label: string; icon: string; tools: UiTool[] };

export function groupTools(tools: UiTool[]): ToolGroup[] {
  const buckets = new Map<ToolKind, UiTool[]>();
  for (const tool of tools) {
    const kind = toolKind(tool.name);
    const bucket = buckets.get(kind);
    if (bucket) bucket.push(tool);
    else buckets.set(kind, [tool]);
  }
  return GROUP_ORDER.filter((kind) => buckets.has(kind)).map((kind) => {
    const meta = kindMeta(kind);
    return { kind, label: meta.label, icon: meta.icon, tools: buckets.get(kind) as UiTool[] };
  });
}

/** Compact digest for the collapsed trace header, e.g. "修改 3 · 运行 2 · 读取 7". */
export function groupDigest(tools: UiTool[]): string {
  return groupTools(tools)
    .map((group) => group.label + " " + group.tools.length)
    .join(" · ");
}

/** Summary shown on a group header inside the expanded trace. */
export function groupSummary(group: ToolGroup): string {
  const failed = group.tools.filter((tool) => tool.state === "failed").length;
  if (group.kind === "edit") {
    let add = 0;
    let del = 0;
    for (const tool of group.tools) {
      const stats = diffStats(tool.diff);
      add += stats.add;
      del += stats.del;
    }
    const base = t("common.fileCountFiles", { n: group.tools.length });
    return add + del > 0 ? `${base} · +${add} −${del}` : base;
  }
  if (group.kind === "command") {
    return t("common.commandsCount", { n: group.tools.length }) + (failed > 0 ? ` · ${t("common.failedCount", { n: failed })}` : "");
  }
  if (group.kind === "read") return t("common.fileCountFiles", { n: group.tools.length });
  if (group.kind === "search") return t("common.timesCount", { n: group.tools.length });
  return t("mission.stepsCount", { n: group.tools.length });
}
