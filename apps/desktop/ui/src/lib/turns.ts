import type { AttachmentMeta, ChatTurn, RunDetail, UiTool } from "../types";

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
    diffs: [],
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
    state: c.success ? "done" : "failed",
    durationMs: c.durationMs,
    output: c.output || "",
    diff: c.diff || "",
    error: c.error || "",
  }));
  const diffs: string[] = [];
  for (const t of tools) {
    if (t.diff && !diffs.includes(t.diff)) diffs.push(t.diff);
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
    diffs,
    verification,
    report: detail.report || null,
    plan: detail.plan || null,
    pendingApproval: null,
    attachments: detail.attachments || [],
  };
}
