import { describe, expect, test } from "nsh/test";
import {
  diffStats,
  groupDigest,
  groupSummary,
  groupTools,
  kindMeta,
  shortSubject,
  toolAction,
  toolKind,
  toolNote,
} from "../../src/lib/tools";
import type { UiTool } from "../../src/types";

function tool(overrides: Partial<UiTool> & { name: string }): UiTool {
  return {
    key: overrides.key || overrides.name,
    arg: "",
    path: "",
    state: "done",
    durationMs: 10,
    output: "",
    diff: "",
    error: "",
    ...overrides,
  };
}

const DIFF = [
  "--- a/src/a.ts",
  "+++ b/src/a.ts",
  "@@ -1,2 +1,3 @@",
  " const a = 1;",
  "-const b = 2;",
  "+const b = 3;",
  "+const c = 4;",
].join("\n");

describe("tools helpers", () => {
  test("toolKind maps every tool family and defaults to other", () => {
    expect(toolKind("write_file")).toBe("edit");
    expect(toolKind("edit_file")).toBe("edit");
    expect(toolKind("replace_symbol_body")).toBe("edit");
    expect(toolKind("run_command")).toBe("command");
    expect(toolKind("ctx_execute")).toBe("command");
    expect(toolKind("ctx_batch")).toBe("command");
    expect(toolKind("search_code")).toBe("search");
    expect(toolKind("ctx_search")).toBe("search");
    for (const name of ["read_file", "read_files", "read_ranges", "inspect_file", "query_json", "list_files", "codegraph_context", "engineering_context"]) {
      expect(toolKind(name)).toBe("read");
    }
    expect(toolKind("ctx_index")).toBe("context");
    expect(toolKind("ctx_stats")).toBe("context");
    expect(toolKind("ctx_purge")).toBe("context");
    expect(toolKind("submit_plan")).toBe("plan");
    expect(toolKind("submit_result")).toBe("plan");
    expect(toolKind("get_project_info")).toBe("plan");
    expect(toolKind("mystery_tool")).toBe("other");
  });

  test("kindMeta and toolAction expose labels with fallbacks", () => {
    expect(kindMeta("edit")).toEqual({ label: "修改", icon: "square-pen" });
    expect(kindMeta("command")).toEqual({ label: "运行", icon: "terminal" });
    expect(kindMeta("other")).toEqual({ label: "其他", icon: "terminal" });
    expect(toolAction("replace_symbol_body")).toBe("替换符号");
    expect(toolAction("engineering_context")).toBe("工程上下文");
    expect(toolAction("unknown_tool")).toBe("unknown_tool");
  });

  test("shortSubject strips edit-count suffixes, trims and truncates to max", () => {
    expect(shortSubject("src/a.ts · 2 edits")).toBe("src/a.ts");
    expect(shortSubject("src/a.ts · 1 edit")).toBe("src/a.ts");
    expect(shortSubject("  src/a.ts  ")).toBe("src/a.ts");
    expect(shortSubject("a".repeat(80), 10)).toBe("aaaaaaaaa…");
    expect(shortSubject("", 10)).toBe("");
  });

  test("diffStats counts added and removed lines only", () => {
    expect(diffStats(DIFF)).toEqual({ add: 2, del: 1 });
    expect(diffStats("")).toEqual({ add: 0, del: 0 });
    expect(diffStats("@@ -1 +1 @@\n ctx")).toEqual({ add: 0, del: 0 });
  });

  test("toolNote prefers errors, then diff stats, then read line counts or command last line", () => {
    expect(toolNote(tool({ name: "run_command", error: "boom\nsecond line", output: "out" }))).toBe("boom");
    expect(toolNote(tool({ name: "edit_file", diff: DIFF }))).toBe("+2 −1");
    expect(toolNote(tool({ name: "read_file", output: "line1\nline2\nline3\n" }))).toBe("3 行");
    expect(toolNote(tool({ name: "run_command", output: "first\n\nsecond\n\n" }))).toBe("second");
    const long = "x".repeat(100);
    expect(toolNote(tool({ name: "run_command", output: long }))).toBe("x".repeat(71) + "…");
    expect(toolNote(tool({ name: "run_command", output: "   " }))).toBe("");
  });

  test("groupTools orders groups by fixed kind order and keeps tool order within a group", () => {
    const tools = [
      tool({ name: "read_file", key: "r1" }),
      tool({ name: "write_file", key: "w1" }),
      tool({ name: "run_command", key: "c1" }),
      tool({ name: "submit_plan", key: "p1" }),
      tool({ name: "write_file", key: "w2" }),
      tool({ name: "search_code", key: "s1" }),
      tool({ name: "ctx_index", key: "x1" }),
      tool({ name: "weird", key: "o1" }),
    ];
    const groups = groupTools(tools);
    expect(groups.map((g) => g.kind)).toEqual(["edit", "command", "search", "read", "context", "plan", "other"]);
    expect(groups[0].tools.map((t) => t.key)).toEqual(["w1", "w2"]);
    expect(groups[1].label).toBe("运行");
    expect(groups[1].tools[0].key).toBe("c1");
  });

  test("groupDigest formats per-group counts in order", () => {
    const tools = [
      tool({ name: "edit_file" }),
      tool({ name: "write_file" }),
      tool({ name: "read_file" }),
      tool({ name: "run_command" }),
    ];
    expect(groupDigest(tools)).toBe("修改 2 · 运行 1 · 读取 1");
    expect(groupDigest([])).toBe("");
  });

  test("groupSummary reports edit diff totals, command failures and per-kind units", () => {
    const editGroup = groupTools([
      tool({ name: "edit_file", diff: DIFF }),
      tool({ name: "edit_file", diff: "@@ -1 +1 @@\n-a\n+b\n+c" }),
    ])[0];
    expect(groupSummary(editGroup)).toBe("2 个文件 · +4 −2");
    const noDiffEdit = groupTools([tool({ name: "write_file" })])[0];
    expect(groupSummary(noDiffEdit)).toBe("1 个文件");
    const commands = groupTools([
      tool({ name: "run_command", state: "failed" }),
      tool({ name: "run_command" }),
    ])[0];
    expect(groupSummary(commands)).toBe("2 条命令 · 1 失败");
    expect(groupSummary(groupTools([tool({ name: "read_file" }), tool({ name: "read_file" })])[0])).toBe("2 个文件");
    expect(groupSummary(groupTools([tool({ name: "search_code" }), tool({ name: "search_code" })])[0])).toBe("2 次");
    expect(groupSummary(groupTools([tool({ name: "submit_plan" })])[0])).toBe("1 步");
    expect(groupSummary(groupTools([tool({ name: "ctx_index" })])[0])).toBe("1 步");
    expect(groupSummary(groupTools([tool({ name: "unknown" })])[0])).toBe("1 步");
  });
});
