import { describe, expect, test } from "nsh/test";
import {
  blocksFromSegments,
  emptyTurn,
  fallbackBlocks,
  liveBlocks,
  mergeChanges,
  turnFromDetail,
  uiToolFromLive,
  uiToolsFromCalls,
} from "../../src/lib/turns";
import type { RunDetail, ToolCallItem, TurnSegment, UiTool } from "../../src/types";

function uiTool(overrides: Partial<UiTool> & { name: string }): UiTool {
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

function call(overrides: Partial<ToolCallItem> & { name: string }): ToolCallItem {
  return {
    id: overrides.id || "c1",
    toolCallId: overrides.toolCallId ?? null,
    argSummary: "",
    args: {},
    success: true,
    durationMs: 5,
    createdAt: 1,
    output: "",
    diff: "",
    path: null,
    error: "",
    ...overrides,
  };
}

describe("turn helpers", () => {
  test("emptyTurn builds a live placeholder turn", () => {
    const turn = emptyTurn("t1", "fix the bug");
    expect(turn.id).toBe("t1");
    expect(turn.prompt).toBe("fix the bug");
    expect(turn.runId).toBeNull();
    expect(turn.live).toBe(true);
    expect(turn.running).toBe(true);
    expect(turn.status).toBe("正在启动 Agent…");
    expect(turn.blocks).toEqual([]);
    expect(turn.changes).toEqual([]);
    expect(turn.attachments).toEqual([]);
    const attachments = [{ name: "a.txt", kind: "file" as const, mimeType: "text/plain", size: 3 }];
    expect(emptyTurn("t2", "x", attachments).attachments).toEqual(attachments);
  });

  test("mergeChanges merges edits per file and strips repeated diff headers", () => {
    const firstDiff = ["diff --git a/src/a.ts b/src/a.ts", "index 111..222 100644", "--- a/src/a.ts", "+++ b/src/a.ts", "@@ -1 +1 @@", "-old", "+new"].join("\n");
    const secondDiff = ["diff --git a/src/a.ts b/src/a.ts", "index 222..333 100644", "--- a/src/a.ts", "+++ b/src/a.ts", "@@ -5 +5 @@", "-x", "+y"].join("\n");
    const tools = [
      uiTool({ key: "1", name: "write_file", path: "src/a.ts", diff: firstDiff }),
      uiTool({ key: "2", name: "edit_file", path: "src/a.ts", diff: secondDiff, diffTruncated: true }),
      uiTool({ key: "3", name: "edit_file", path: "src/b.ts", diff: "@@ -1 +1 @@\n-1\n+2" }),
      uiTool({ key: "4", name: "read_file", path: "src/c.ts", diff: "" }),
      uiTool({ key: "5", name: "replace_symbol_body", path: "src/d.ts", diff: "@@ -1 +1 @@\n-a\n+b" }),
    ];
    const merged = mergeChanges(tools, [
      { path: "src/a.ts", tool: "write_file" },
      { path: "src/e.ts", tool: "write_file" },
      { path: "src/b.ts", tool: "edit_file" },
    ]);
    expect(merged.map((c) => c.path)).toEqual(["src/a.ts", "src/b.ts", "src/d.ts", "src/e.ts"]);
    const a = merged[0];
    expect(a.tool).toBe("edit_file");
    expect(a.diffTruncated).toBe(true);
    expect(a.diff.split("diff --git").length).toBe(2);
    expect(a.diff.split("+++ b/src/a.ts").length).toBe(2);
    expect(a.diff).toContain("+y");
    expect(merged[3]).toEqual({ path: "src/e.ts", diff: "", tool: "write_file" });
    // disabled tools without a path are ignored
    expect(mergeChanges([uiTool({ name: "write_file", path: "" })])).toEqual([]);
  });

  test("uiToolsFromCalls maps tool call fields and success state", () => {
    const tools = uiToolsFromCalls([
      call({ id: "c1", name: "read_file", argSummary: "src/a.ts", path: "src/a.ts", success: true, durationMs: 12, output: "out", diff: "", error: "" }),
      call({ id: "c2", name: "edit_file", argSummary: "src/b.ts", success: false, error: "EDIT_CONFLICT", diffTruncated: true }),
    ]);
    expect(tools[0]).toMatchObject({ key: "c1", name: "read_file", arg: "src/a.ts", path: "src/a.ts", state: "done", durationMs: 12, output: "out" });
    expect(tools[1]).toMatchObject({ key: "c2", state: "failed", error: "EDIT_CONFLICT", diffTruncated: true });
    expect(uiToolsFromCalls([])).toEqual([]);
  });

  test("uiToolFromLive falls back to a positional key", () => {
    const tool = uiToolFromLive({ id: "", name: "run_command", arg: "nsh test", state: "running", durationMs: 3 }, 2);
    expect(tool.key).toBe("run_command-2");
    expect(tool.state).toBe("running");
    const named = uiToolFromLive({ id: "tool-9", name: "read_file", arg: "a", state: "done", durationMs: 1 }, 0);
    expect(named.key).toBe("tool-9");
  });

  test("blocksFromSegments merges adjacent tool segments and drops empty text", () => {
    const segments: TurnSegment[] = [
      { type: "text", text: "" },
      { type: "text", text: "hello" },
      { type: "tool", name: "read_file", arg: "a" },
      { type: "tool", name: "read_file", arg: "b", toolCallId: "id-2" },
      { type: "thinking", text: "hmm" },
      { type: "compaction", reason: "threshold", tokensBefore: 100, summary: "sum", aborted: true, errorMessage: "x", done: false },
      { type: "text", text: "bye" },
    ];
    const blocks = blocksFromSegments(segments);
    expect(blocks.map((b) => b.kind)).toEqual(["text", "tools", "thinking", "compaction", "text"]);
    const toolsBlock = blocks[1] as Extract<(typeof blocks)[number], { kind: "tools" }>;
    expect(toolsBlock.tools.map((t) => t.arg)).toEqual(["a", "b"]);
    expect(toolsBlock.tools[1].key).toBe("id-2");
    const compaction = blocks[3] as Extract<(typeof blocks)[number], { kind: "compaction" }>;
    expect(compaction).toEqual({ kind: "compaction", reason: "threshold", tokensBefore: 100, summary: "sum", aborted: true, errorMessage: "x", pending: true });
    // compaction defaults
    const defaults = blocksFromSegments([{ type: "compaction" }])[0] as Extract<(typeof blocks)[number], { kind: "compaction" }>;
    expect(defaults).toMatchObject({ reason: "threshold", tokensBefore: 0, summary: "", aborted: false, errorMessage: "", pending: false });
  });

  test("fallbackBlocks keeps text then all tools", () => {
    expect(fallbackBlocks("", [])).toEqual([]);
    const tools = [uiTool({ name: "read_file" })];
    expect(fallbackBlocks("hi", [])).toEqual([{ kind: "text", text: "hi" }]);
    expect(fallbackBlocks("hi", tools)).toEqual([
      { kind: "text", text: "hi" },
      { kind: "tools", tools },
    ]);
  });

  test("liveBlocks falls back without segments and resolves live tools by id with segments", () => {
    const baseLive = {
      running: true,
      status: "running",
      text: "live text",
      tools: [{ id: "t1", name: "run_command", arg: "cargo test", state: "running", durationMs: 20 }],
      error: null,
      usage: { total: 0, costUsd: 0 },
      model: "",
      sessionId: "s",
      threadId: "th",
      startedAt: 1,
      finishedAt: null,
      elapsedMs: 10,
      pendingApproval: null,
    };
    expect(liveBlocks(baseLive as any).map((b) => b.kind)).toEqual(["text", "tools"]);
    const withSegments = {
      ...baseLive,
      segments: [{ type: "tool", toolCallId: "t1", name: "run_command", arg: "cargo test" }],
    };
    const blocks = liveBlocks(withSegments as any);
    expect(blocks).toHaveLength(1);
    expect(blocks[0].kind).toBe("tools");
    const tool = (blocks[0] as any).tools[0];
    expect(tool.state).toBe("running");
    expect(tool.key).toBe("t1");
  });

  test("turnFromDetail reconstructs a saved turn with blocks, changes, verification and totals", () => {
    const callItem = call({
      id: "tc1",
      toolCallId: "id-1",
      name: "edit_file",
      argSummary: "src/a.ts",
      path: "src/a.ts",
      durationMs: 50,
      diff: "@@ -1 +1 @@\n-a\n+b",
      diffTruncated: false,
    });
    const detail = {
      run: { id: "r1", request: "edit a", status: "completed", createdAt: 1000, updatedAt: 1600, transcriptError: null },
      transcript: "all done",
      toolCalls: [callItem],
      files: [{ path: "src/a.ts", tool: "edit_file" }, { path: "src/new.ts", tool: "write_file" }],
      segments: [{ type: "tool", toolCallId: "id-1" }, { type: "text", text: "all done" }],
      verification: [],
      attachments: [],
      plan: null,
      report: null,
      usage: null,
      skills: ["review-changes"],
    } as unknown as RunDetail;
    const turn = turnFromDetail(detail, "fallback prompt");
    expect(turn.id).toBe("run-r1");
    expect(turn.prompt).toBe("edit a");
    expect(turn.live).toBe(false);
    expect(turn.status).toBe("completed");
    expect(turn.error).toBeNull();
    expect(turn.elapsedMs).toBe(600);
    expect(turn.blocks.map((b) => b.kind)).toEqual(["tools", "text"]);
    expect(turn.changes.map((c) => c.path)).toEqual(["src/a.ts", "src/new.ts"]);
    expect(turn.skills).toEqual(["review-changes"]);
    expect(turn.verification).toBeNull();

    // Without segments: transcript + tools fallback; failed run gets a generic error.
    const failed = {
      run: { id: "r2", request: "x", status: "failed", createdAt: 0, updatedAt: 0, transcriptError: "bad" },
      transcript: "partial",
      toolCalls: [],
      files: [],
      verification: [{ outcome: "failed", level: "L1", result: {} }, { outcome: "passed", level: "L2", result: {} }],
      report: { wall_time_ms: 900 },
      attachments: [],
    } as unknown as RunDetail;
    const failedTurn = turnFromDetail(failed, "fallback");
    expect(failedTurn.blocks).toEqual([{ kind: "text", text: "partial" }]);
    expect(failedTurn.error).toBe("bad");
    expect(failedTurn.elapsedMs).toBe(900);
    expect(failedTurn.verification).toEqual({ outcome: "passed", level: "L2", result: {} });
  });
});
