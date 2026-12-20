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

export const APPROVAL_POLICY_OPTIONS: SelectOption[] = [
  { value: "allow", title: "项目内写入自动允许（当前）" },
  { value: "ask", title: "每次写入前询问" },
  { value: "readonly", title: "只读模式" },
];
