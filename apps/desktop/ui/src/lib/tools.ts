import type { UiTool } from "../types";
import { parseDiffLines } from "./diff";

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

const KIND_META: Record<ToolKind, { label: string; icon: string }> = {
  edit: { label: "修改", icon: "square-pen" },
  command: { label: "运行", icon: "terminal" },
  read: { label: "读取", icon: "file" },
  search: { label: "搜索", icon: "search" },
  context: { label: "索引", icon: "database" },
  plan: { label: "计划", icon: "list" },
  other: { label: "其他", icon: "terminal" },
};

const TOOL_ACTIONS: Record<string, string> = {
  read_file: "读取",
  read_files: "读取",
  read_ranges: "读取片段",
  inspect_file: "读取",
  read_reference: "参考",
  read_symbols: "读取符号",
  get_file_outline: "大纲",
  get_public_api: "公共 API",
  query_json: "查询",
  list_files: "浏览",
  search_code: "搜索",
  write_file: "写入",
  edit_file: "编辑",
  replace_symbol_body: "替换符号",
  run_command: "运行",
  ctx_execute: "运行",
  ctx_batch: "批量运行",
  ctx_index: "索引",
  ctx_search: "搜索索引",
  ctx_stats: "索引统计",
  ctx_purge: "清理索引",
  submit_plan: "提交计划",
  submit_result: "提交结果",
  get_project_info: "项目信息",
  codegraph_context: "代码图",
  codegraph_impact: "影响分析",
  engineering_context: "工程上下文",
};

const GROUP_ORDER: ToolKind[] = ["edit", "command", "search", "read", "context", "plan", "other"];

export function toolKind(name: string): ToolKind {
  return TOOL_KINDS[name] || "other";
}

export function kindMeta(kind: ToolKind): { label: string; icon: string } {
  return KIND_META[kind];
}

export function toolAction(name: string): string {
  return TOOL_ACTIONS[name] || name;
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
  if (toolKind(tool.name) === "read") return `${output.split("\n").length} 行`;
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
    const base = group.tools.length + " 个文件";
    return add + del > 0 ? `${base} · +${add} −${del}` : base;
  }
  if (group.kind === "command") {
    return group.tools.length + " 条命令" + (failed > 0 ? ` · ${failed} 失败` : "");
  }
  if (group.kind === "read") return group.tools.length + " 个文件";
  if (group.kind === "search") return group.tools.length + " 次";
  return group.tools.length + " 步";
}
