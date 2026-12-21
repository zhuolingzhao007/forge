import type { AttachmentMeta, ChangeItem, ChatTurn, RunDetail, UiTool } from "../types";

export function emptyTurn(id: string, prompt: string, attachments: AttachmentMeta[] = []): ChatTurn {
  return {
    id,
    prompt,
    runId: null,
    live: true,
    text: "",
    tools: [],
    running: true,
    status: "正在启动 Agent…",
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

export function turnFromDetail(detail: RunDetail, promptFallback: string): ChatTurn {
  const run = detail.run;
  const tools: UiTool[] = (detail.toolCalls || []).map((c) => ({
    key: c.id,
    name: c.name,
    arg: c.argSummary,
    path: c.path || "",
    state: c.success ? "done" : "failed",
    durationMs: c.durationMs,
    output: c.output || "",
    diff: c.diff || "",
    error: c.error || "",
  }));
  // One entry per file: edits are merged so a click in the change card shows the
  // complete diff for that file instead of a per-tool fragment.
  const changes: ChangeItem[] = [];
  const byPath = new Map<string, ChangeItem>();
  for (const tool of tools) {
    if (!tool.path || !["write_file", "edit_file", "replace_symbol_body"].includes(tool.name)) continue;
    const existing = byPath.get(tool.path);
    if (existing) {
      existing.diff = [existing.diff, tool.diff].filter(Boolean).join("\n");
      if (tool.name !== "write_file") existing.tool = "edit_file";
    } else {
      const item: ChangeItem = { path: tool.path, diff: tool.diff, tool: tool.name };
      byPath.set(tool.path, item);
      changes.push(item);
    }
  }
  for (const file of detail.files || []) {
    if (!file.path || byPath.has(file.path)) continue;
    const item: ChangeItem = { path: file.path, diff: "", tool: file.tool };
    byPath.set(file.path, item);
    changes.push(item);
  }
  const verification = (detail.verification || []).length > 0
    ? detail.verification[detail.verification.length - 1]
    : null;
  const elapsedMs = run && run.updatedAt && run.createdAt
    ? Math.max(0, run.updatedAt - run.createdAt)
    : (detail.report ? detail.report.wall_time_ms : 0);
  const error = run?.transcriptError || (run?.status === "failed" ? "运行失败，请检查模型与项目配置" : null);
  return {
    id: "run-" + (run?.id || Date.now()),
    prompt: run?.request || promptFallback,
    runId: run?.id || null,
    live: false,
    text: detail.transcript || "",
    tools,
    running: false,
    status: run?.status || "completed",
    error,
    usage: detail.usage || null,
    elapsedMs,
    files: detail.files || [],
    changes,
    verification,
    report: detail.report || null,
    plan: detail.plan || null,
    pendingApproval: null,
    attachments: detail.attachments || [],
  };
}
