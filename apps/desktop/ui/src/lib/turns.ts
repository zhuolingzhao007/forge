import type {
  AttachmentMeta,
  ChangeItem,
  ChatBlock,
  ChatTurn,
  LiveRun,
  LiveTool,
  RunDetail,
  ToolCallItem,
  TurnSegment,
  UiTool,
} from "../types";
import { t } from "../i18n";

export function emptyTurn(id: string, prompt: string, attachments: AttachmentMeta[] = []): ChatTurn {
  return {
    id,
    prompt,
    runId: null,
    live: true,
    text: "",
    tools: [],
    blocks: [],
    running: true,
    status: t("status.startingAgent"),
    error: null,
    usage: null,
    elapsedMs: 0,
    files: [],
    changes: [],
    verification: null,
    report: null,
    plan: null,
    pendingApproval: null,
    attachments,
  };
}

/** Strips only the leading file headers (`diff --git`/`index`, then the `--- ` + `+++ ` pair) of a diff fragment. */
function diffBody(diff: string): string {
  const lines = diff.split("\n");
  let i = 0;
  while (i < lines.length && (lines[i].startsWith("diff --git") || lines[i].startsWith("index "))) i += 1;
  if (i + 1 < lines.length && lines[i].startsWith("--- ") && lines[i + 1].startsWith("+++ ")) i += 2;
  return lines.slice(i).join("\n");
}

/** One entry per file: edits are merged so a click shows the complete diff for that file. */
export function mergeChanges(tools: UiTool[], files: { path: string; tool: string }[] = []): ChangeItem[] {
  const changes: ChangeItem[] = [];
  const byPath = new Map<string, ChangeItem>();
  for (const tool of tools) {
    if (!tool.path || !["write_file", "edit_file", "replace_symbol_body"].includes(tool.name)) continue;
    const existing = byPath.get(tool.path);
    if (existing) {
      // Keep the first fragment's headers and append the rest body-only so the
      // merged diff stays one file (a repeated `+++` would split the patch).
      existing.diff = [existing.diff, diffBody(tool.diff)].filter(Boolean).join("\n");
      existing.diffTruncated = existing.diffTruncated || tool.diffTruncated;
      if (tool.name !== "write_file") existing.tool = "edit_file";
    } else {
      const item: ChangeItem = { path: tool.path, diff: tool.diff, tool: tool.name, diffTruncated: tool.diffTruncated };
      byPath.set(tool.path, item);
      changes.push(item);
    }
  }
  for (const file of files) {
    if (!file.path || byPath.has(file.path)) continue;
    const item: ChangeItem = { path: file.path, diff: "", tool: file.tool };
    byPath.set(file.path, item);
    changes.push(item);
  }
  return changes;
}

export function uiToolsFromCalls(calls: ToolCallItem[]): UiTool[] {
  return (calls || []).map((c) => ({
    key: c.id,
    name: c.name,
    arg: c.argSummary,
    path: c.path || "",
    state: c.success ? "done" : "failed",
    durationMs: c.durationMs,
    output: c.output || "",
    diff: c.diff || "",
    diffTruncated: c.diffTruncated === true,
    error: c.error || "",
  }));
}

export function uiToolFromLive(tool: LiveTool, index: number): UiTool {
  return {
    key: tool.id || tool.name + "-" + index,
    name: tool.name,
    arg: tool.arg,
    path: tool.path || "",
    state: tool.state,
    durationMs: tool.durationMs,
    output: tool.output || "",
    diff: tool.diff || "",
    error: tool.error || "",
  };
}

type ToolSegment = Extract<TurnSegment, { type: "tool" }>;

function toolFromSegment(seg: ToolSegment, index: number): UiTool {
  return {
    key: seg.toolCallId || (seg.name || "tool") + "-" + index,
    name: seg.name || "tool",
    arg: seg.arg || "",
    path: "",
    state: seg.state === "failed" ? "failed" : "done",
    durationMs: seg.durationMs || 0,
    output: "",
    diff: "",
    error: "",
  };
}

/** Chronological display blocks; adjacent tool segments share one execution trace. */
export function blocksFromSegments(
  segments: TurnSegment[],
  resolveTool: (seg: ToolSegment, index: number) => UiTool = toolFromSegment,
): ChatBlock[] {
  const blocks: ChatBlock[] = [];
  segments.forEach((seg, index) => {
    if (seg.type === "text") {
      if (seg.text) blocks.push({ kind: "text", text: seg.text });
    } else if (seg.type === "thinking") {
      if (seg.text) blocks.push({ kind: "thinking", text: seg.text });
    } else if (seg.type === "compaction") {
      blocks.push({
        kind: "compaction",
        reason: seg.reason || "threshold",
        tokensBefore: seg.tokensBefore || 0,
        summary: seg.summary || "",
        aborted: seg.aborted === true,
        errorMessage: seg.errorMessage || "",
        pending: seg.done === false,
      });
    } else if (seg.type === "tool") {
      const tool = resolveTool(seg, index);
      const last = blocks[blocks.length - 1];
      if (last && last.kind === "tools") last.tools.push(tool);
      else blocks.push({ kind: "tools", tools: [tool] });
    }
  });
  return blocks;
}

/** Fallback for runs saved before segment history existed: one text block, then all tools. */
export function fallbackBlocks(text: string, tools: UiTool[]): ChatBlock[] {
  const blocks: ChatBlock[] = [];
  if (text) blocks.push({ kind: "text", text });
  if (tools.length > 0) blocks.push({ kind: "tools", tools });
  return blocks;
}

/** Live streaming blocks, resolving tool segments against the live tool list. */
export function liveBlocks(live: LiveRun): ChatBlock[] {
  const segments = live.segments || [];
  if (segments.length === 0) {
    return fallbackBlocks(live.text || "", (live.tools || []).map(uiToolFromLive));
  }
  return blocksFromSegments(segments, (seg, index) => {
    const at = seg.toolCallId ? (live.tools || []).findIndex((tool) => tool.id === seg.toolCallId) : -1;
    return at >= 0 ? uiToolFromLive(live.tools[at], at) : toolFromSegment(seg, index);
  });
}

export function turnFromDetail(detail: RunDetail, promptFallback: string): ChatTurn {
  const run = detail.run;
  const calls = detail.toolCalls || [];
  const tools = uiToolsFromCalls(calls);
  const toolsByCallId = new Map<string, UiTool>();
  calls.forEach((call, index) => {
    if (call.toolCallId) toolsByCallId.set(call.toolCallId, tools[index]);
  });
  const segments = detail.segments || [];
  const blocks = segments.length > 0
    ? blocksFromSegments(segments, (seg, index) => (seg.toolCallId && toolsByCallId.get(seg.toolCallId)) || toolFromSegment(seg, index))
    : fallbackBlocks(detail.transcript || "", tools);
  const changes = mergeChanges(tools, detail.files || []);
  const verification = (detail.verification || []).length > 0
    ? detail.verification[detail.verification.length - 1]
    : null;
  const elapsedMs = run && run.updatedAt && run.createdAt
    ? Math.max(0, run.updatedAt - run.createdAt)
    : (detail.report ? detail.report.wall_time_ms : 0);
  const error = run?.transcriptError || (run?.status === "failed" ? t("error.runFailedConfig") : null);
  return {
    id: "run-" + (run?.id || Date.now()),
    prompt: run?.request || promptFallback,
    runId: run?.id || null,
    missionId: run?.missionId,
    live: false,
    text: detail.transcript || "",
    tools,
    blocks,
    running: false,
    status: run?.status || "completed",
    error,
    usage: detail.usage || null,
    elapsedMs,
    files: detail.files || [],
    changes,
    skills: detail.skills || [],
    verification,
    report: detail.report || null,
    plan: detail.plan || null,
    pendingApproval: null,
    attachments: detail.attachments || [],
  };
}

export function unsavedTurn(turn: ChatTurn, run: LiveRun): ChatTurn {
  return {
    ...turn,
    live: false,
    running: false,
    status: t("status.saveFailedRecovery"),
    error: run.error || t("error.saveResultFailed"),
    text: run.text || "",
    blocks: liveBlocks(run),
  };
}
