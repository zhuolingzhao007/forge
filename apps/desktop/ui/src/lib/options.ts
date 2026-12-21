export type SelectOption = { value: string; title: string };

export const AGENT_OPTIONS: SelectOption[] = [
  { value: "1", title: "1 个 Agent" },
  { value: "2", title: "2 个 Agent" },
  { value: "3", title: "3 个 Agent" },
  { value: "4", title: "4 个 Agent" },
  { value: "6", title: "6 个 Agent" },
  { value: "8", title: "8 个 Agent" },
];

export const VERIFY_LEVELS = [
  { value: "L1", title: "L1 · 类型与 lint", desc: "类型检查与 lint" },
  { value: "L2", title: "L2 · 定向测试", desc: "定向测试与单测" },
  { value: "L3", title: "L3 · 全量测试", desc: "全量测试" },
  { value: "L4", title: "L4 · 集成测试", desc: "集成测试" },
  { value: "L5", title: "L5 · 完整验证", desc: "发布前完整验证" },
];

export const TEAM_VERIFY_OPTIONS: SelectOption[] = [
  { value: "none", title: "不自动验证" },
  ...VERIFY_LEVELS.map(({ value, title }) => ({ value, title })),
];

export const THINKING_LEVELS = [
  { value: "off", title: "关闭（不思考）", short: "关闭" },
  { value: "minimal", title: "极低（minimal）", short: "极低" },
  { value: "low", title: "低（low）", short: "低" },
  { value: "medium", title: "中（默认 · medium）", short: "中" },
  { value: "high", title: "高（high）", short: "高" },
  { value: "xhigh", title: "最高（Max · xhigh）", short: "最高" },
];

export const THINKING_LEVEL_OPTIONS: SelectOption[] = THINKING_LEVELS.map(({ value, title }) => ({ value, title }));

export type ApprovalPolicyOption = {
  value: string;
  label: string;
  description: string;
};

export const APPROVAL_POLICY_OPTIONS: ApprovalPolicyOption[] = [
  { value: "allow", label: "项目内自动允许写入", description: "读写文件与执行命令不再询问（仅本次对话）" },
  { value: "ask", label: "每次写入前询问", description: "写入文件或执行命令前显示审批卡片" },
  { value: "readonly", label: "只读模式", description: "禁止写入文件与执行命令" },
];
