export const KIND_LABELS: Record<string, string> = {
  repeated_command: "重复命令",
  repeated_file_read: "重复读取文件",
  repeated_diagnostic: "重复诊断",
  repeated_probe: "重复探测",
  excessive_context: "上下文过大",
  excessive_model_requests: "模型请求过多",
  context_overflow: "上下文溢出",
  missing_knowledge: "缺少知识",
  missing_tool: "缺少工具",
  missing_capability: "缺少能力",
  contract_mismatch: "契约不一致",
  duplicate_implementation: "重复实现",
  build_contention: "构建争抢",
  resource_wait: "资源等待",
  unnecessary_agent: "冗余 Agent",
  long_critical_path: "关键路径过长",
  user_correction: "用户纠正",
  user_rejected_change: "用户拒绝变更",
  failed_correction: "修正失败",
  regression: "引入回归",
  successful_strategy: "成功策略",
  successful_correction: "成功修正",
};

export const TARGET_LABELS: Record<string, string> = {
  knowledge: "知识",
  skill: "技能",
  agent: "Agent",
  team: "团队",
  tool: "工具",
  provider: "供应商",
  workflow: "工作流",
  context_policy: "上下文策略",
  runtime_component: "运行时组件",
  runtime_bundle: "运行时包",
  playbook: "记忆手册",
};

export const STATUS_LABELS: Record<string, string> = {
  open: "待处理",
  accepted: "已采纳",
  promoted: "已晋升",
  rejected: "已拒绝",
  dismissed: "已忽略",
  candidate: "待验证",
  proposed: "待验证",
  eligible: "可晋升",
  awaiting_approval: "待审批",
  planning: "规划中",
  planned: "待运行",
  running: "运行中",
  experimenting: "实验中",
  evaluated: "已评估",
  inconclusive: "结论不明",
  rolled_back: "已回滚",
};

export type ChipTone = "default" | "success" | "accent" | "warning" | "danger";

export const kindLabel = (kind: string) => KIND_LABELS[kind] || kind;
export const targetLabel = (kind: string) => TARGET_LABELS[kind] || kind;
export const statusLabel = (status: string) => STATUS_LABELS[status] || status;

export const statusTone = (status: string): ChipTone =>
  status === "promoted" || status === "evaluated" || status === "accepted" || status === "eligible"
    ? "success"
    : status === "rejected" || status === "inconclusive"
      ? "danger"
      : status === "awaiting_approval" || status === "candidate" || status === "proposed" || status === "experimenting"
        ? "accent"
        : "default";

export const INSIGHT_AREA_LABELS: Record<string, string> = {
  performance: "性能",
  workflow: "流程",
  context: "上下文",
  tools: "工具",
  verification: "验证",
  quality: "质量",
};

export const INSIGHT_PRIORITY_LABELS: Record<string, string> = {
  high: "高优先",
  medium: "中优先",
  low: "低优先",
};

export const insightAreaLabel = (area: string): string => INSIGHT_AREA_LABELS[area] || area;
export const insightPriorityLabel = (priority: string): string =>
  INSIGHT_PRIORITY_LABELS[priority] || priority;
export const insightPriorityTone = (priority: string): ChipTone =>
  priority === "high" ? "danger" : priority === "low" ? "default" : "warning";

export const verdictLabel = (verdict: string): string =>
  ({ improved: "改善", neutral: "持平", regressed: "变差", no_data: "暂无数据" })[verdict] || verdict;

export const verdictTone = (verdict: string): ChipTone =>
  verdict === "improved" ? "success" : verdict === "regressed" ? "danger" : "default";

export const formatMs = (ms: number): string => {
  if (!ms || ms <= 0) return "0 ms";
  if (ms >= 60000) return `${(ms / 60000).toFixed(1)} 分钟`;
  if (ms >= 1000) return `${(ms / 1000).toFixed(1)} 秒`;
  return `${Math.round(ms)} ms`;
};

export const truncateText = (text: string, max: number): string =>
  text.length > max ? `${text.slice(0, max)}…` : text;
