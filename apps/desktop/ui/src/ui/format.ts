import { findModel } from "../lib/models";
import { THINKING_LEVELS } from "../lib/options";
import type { MissionAttention, ModelInfo } from "../types";

export function graphFreshnessLabel(freshness?: string): string {
  switch (freshness) {
    case "current": return "已更新";
    case "updating": return "更新中";
    case "partially_stale": return "部分过期";
    case "stale": return "已过期";
    default: return "版本待核对";
  }
}

export function relativeTime(ts: number): string {
  const diff = Math.max(0, Date.now() - ts);
  const min = Math.floor(diff / 60000);
  if (min < 1) return "刚刚";
  if (min < 60) return `${min} 分钟前`;
  const hours = Math.floor(min / 60);
  if (hours < 24) return `${hours} 小时前`;
  const days = Math.floor(hours / 24);
  return `${days} 天前`;
}

export function formatDuration(ms: number): string {
  if (!ms || ms <= 0) return "—";
  if (ms < 1000) return `${Math.round(ms)}ms`;
  if (ms < 60000) return `${(ms / 1000).toFixed(1)}s`;
  const min = Math.floor(ms / 60000);
  const sec = Math.round((ms % 60000) / 1000);
  return `${min}m ${sec}s`;
}

export function formatTokens(n: number): string {
  if (!n || n <= 0) return "—";
  if (n < 1000) return String(n);
  if (n < 1_000_000) return `${(n / 1000).toFixed(1)}K`;
  return `${(n / 1_000_000).toFixed(2)}M`;
}

export function formatCost(usd: number): string {
  if (!usd || usd <= 0) return "—";
  if (usd < 0.01) return `$${usd.toFixed(4)}`;
  return `$${usd.toFixed(2)}`;
}

export function formatBytes(n: number): string {
  if (!n || n <= 0) return "0 B";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(n < 10240 ? 1 : 0)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

type MissionPhase = { status: string; attention?: MissionAttention | null };

/** Mission wording everywhere: what the user has to do wins over "running". */
export function missionStatusLabel(m: MissionPhase): string {
  if (m.attention === "failure") return "需要处理";
  if (m.attention === "approval") return "等你确认";
  return statusLabel(m.status);
}

export function missionStatusTone(m: MissionPhase): ReturnType<typeof statusTone> {
  if (m.attention === "failure") return "danger";
  if (m.attention === "approval") return "warning";
  return statusTone(m.status);
}

export function statusLabel(status: string): string {
  switch (status) {
    case "completed": return "已完成";
    case "failed": return "失败";
    case "cancelled": return "已取消";
    case "executing":
    case "running": return "执行中";
    case "exploring": return "探索中";
    case "planning": return "规划中";
    case "verifying": return "验证中";
    case "integrating": return "集成中";
    case "reviewing": return "审查中";
    case "paused": return "已暂停";
    case "recovering": return "恢复中";
    case "waiting_approval": return "待审批";
    case "created": return "等待";
    case "interrupted": return "已中断";
    case "draft": return "草稿";
    case "pending": return "待开始";
    case "gating": return "门禁检查中";
    case "passed": return "已通过";
    case "skipped": return "已跳过";
    case "ready": return "就绪";
    case "blocked": return "等待前置";
    case "merged": return "已合并";
    case "stale": return "已过期";
    case "superseded": return "已替代";
    case "queued": return "排队中";
    case "submitted": return "已提交";
    case "accepted": return "已接受";
    case "rejected": return "已拒绝";
    case "aborted": return "已中止";
    case "takeover": return "接管中";
    case "waiting_human": return "等待确认";
    case "waiting_review": return "等待评审";
    case "judged": return "已评判";
    case "open": return "待处理";
    case "answered": return "已处理";
    case "planning": return "规划中";
    default: return status || "就绪";
  }
}

export function statusTone(status: string): "success" | "danger" | "warning" | "accent" | "default" {
  if (status === "completed") return "success";
  if (status === "failed") return "danger";
  if (["executing", "running", "verifying", "exploring", "planning", "integrating", "reviewing"].includes(status)) return "accent";
  if (["cancelled", "paused", "recovering", "waiting_approval", "created", "draft", "pending", "blocked", "waiting_human", "waiting_review", "open", "queued", "stale"].includes(status)) return "warning";
  if (["merged", "accepted", "passed", "answered"].includes(status)) return "success";
  if (["rejected", "aborted", "superseded"].includes(status)) return "danger";
  if (["gating", "ready", "submitted", "takeover", "judging", "planning"].includes(status)) return "accent";
  return "default";
}

export function outcomeLabel(outcome: string): string {
  switch (outcome) {
    case "passed": return "通过";
    case "failed": return "失败";
    case "inconclusive": return "不确定";
    case "blocked": return "阻塞";
    case "cancelled": return "已取消";
    case "not_run": return "未运行";
    default: return outcome;
  }
}

export function toolLabel(name: string): string {
  switch (name) {
    case "read_file":
    case "read_files":
    case "read_ranges":
    case "inspect_file":
      return "读取";
    case "write_file":
      return "写入";
    case "edit_file":
    case "replace_symbol_body":
      return "编辑";
    case "search_code":
      return "搜索";
    case "list_files":
      return "列出";
    case "run_command":
      return "运行命令";
    case "query_json":
      return "查询 JSON";
    case "get_file_outline":
    case "read_symbols":
    case "get_public_api":
      return "查看符号";
    case "read_reference":
      return "读取参考";
    case "codegraph_context":
    case "codegraph_impact":
    case "engineering_context":
      return "代码图";
    case "submit_plan":
      return "提交计划";
    case "submit_result":
      return "提交结果";
    case "get_project_info":
      return "项目信息";
    case "ctx_execute":
      return "运行脚本";
    case "ctx_batch":
      return "批量命令";
    case "ctx_index":
      return "建立索引";
    case "ctx_search":
      return "搜索索引";
    case "ctx_stats":
      return "索引统计";
    case "ctx_purge":
      return "清理索引";
    default:
      return "";
  }
}

export function toolIcon(name: string): string {
  switch (name) {
    case "search_code": return "search";
    case "read_file": return "file";
    case "list_files": return "list";
    case "write_file":
    case "edit_file": return "square-pen";
    case "run_command": return "terminal";
    case "submit_plan": return "list";
    case "submit_result": return "circle-check";
    case "get_project_info": return "folder";
    case "ctx_index":
    case "ctx_search":
    case "ctx_stats":
    case "ctx_purge": return "database";
    case "ctx_execute":
    case "ctx_batch": return "terminal";
    default: return "terminal";
  }
}

export function kindLabel(kind: string): string {
  switch (kind) {
    case "fact": return "事实";
    case "convention": return "约定";
    case "pitfall": return "坑";
    case "note": return "笔记";
    default: return kind;
  }
}

export function projectPathLabel(root: string): string {
  return root.startsWith("forge:detached:") ? "原目录已解绑" : root;
}

export function shortPath(root: string): string {
  const home = "/Users/";
  if (root.startsWith(home)) {
    const rest = root.slice(home.length);
    const slash = rest.indexOf("/");
    if (slash > 0) return "~" + rest.slice(slash);
  }
  return projectPathLabel(root);
}

export function strategyLabel(strategy: string): string {
  if (!strategy) return "";
  return strategy.charAt(0).toUpperCase() + strategy.slice(1);
}

export function modelLabel(value: string, models: ModelInfo[]): string {
  if (!value || value === "auto") return "Auto · 首个可用";
  const found = findModel(models, value);
  return found ? `${found.provider} / ${found.id}` : value.replace("::", " / ");
}

export function approvalPolicyLabel(policy: string | undefined): string {
  if (policy === "ask") return "每次写入前询问";
  if (policy === "readonly") return "只读模式";
  return "项目内自动允许写入";
}

export function thinkingLevelLabel(level: string | undefined): string {
  const found = THINKING_LEVELS.find((item) => item.value === level);
  return found ? found.short : "中";
}

export function isActiveStatus(status: string): boolean {
  return ["executing", "running", "verifying", "exploring", "planning", "integrating", "reviewing"].includes(status);
}


export function depTone(status: string | undefined): "success" | "danger" | "warning" | "accent" | "default" {
  if (!status) return "default";
  if (status === "succeeded") return "success";
  if (status === "failed") return "danger";
  if (status === "running" || status === "verifying") return "accent";
  if (status === "waiting_approval" || status === "waiting_question" || status === "blocked") return "warning";
  return "default";
}


export function stageKindLabel(kind: string): string {
  switch (kind) {
    case "spec": return "需求";
    case "plan": return "计划";
    case "implement": return "执行";
    case "verify": return "验证";
    case "deliver": return "交付";
    case "retro": return "复盘";
    case "repro": return "复现";
    case "baseline": return "基线";
    default: return kind;
  }
}

export function gateNameLabel(name: string): string {
  switch (name) {
    case "plan_lint": return "计划检查";
    case "architect_review": return "架构评审";
    case "plan_approval": return "计划审批";
    case "spec_approval": return "需求确认";
    case "tasks_merged": return "任务完成校验";
    case "redteam": return "红队评审";
    case "acceptance": return "验收确认";
    default: return name;
  }
}

export function inboxKindLabel(kind: string): string {
  switch (kind) {
    case "approval": return "等待审批";
    case "tool_approval": return "工具操作审批";
    case "plan_change": return "计划变更审批";
    case "triage": return "失败需要人工处理";
    case "env": return "环境问题需要人工处理";
    case "replan": return "重复失败，需要重新规划";
    case "redteam": return "红队结果需要确认";
    case "planner_error": return "规划失败";
    default: return kind;
  }
}

export function timeHM(ts: number): string {
  const d = new Date(ts);
  const pad = (n: number) => (n < 10 ? "0" + n : String(n));
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}


export function pipelineLabel(pipeline: string): string {
  switch (pipeline) {
    case "quick": return "快速";
    case "standard": return "标准";
    case "full": return "完整";
    case "bugfix": return "修复";
    case "refactor": return "重构";
    default: return pipeline;
  }
}
