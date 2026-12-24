export type SelectOption = { value: string; title: string };

export const VERIFY_LEVELS = [
  {
    value: "L1",
    shortTitle: "类型与 lint",
    title: "L1 · 类型与 lint",
    cap: "type-check、lint",
    desc: "只跑类型检查与静态 lint（内置：cargo check、npm run lint/typecheck、swift build）。速度最快，对话改完文件后的自动检查就是 L1。",
  },
  {
    value: "L2",
    shortTitle: "类型/lint + 测试",
    title: "L2 · 类型/lint + 测试",
    cap: "type-check、lint、targeted-test、test",
    desc: "在类型/lint 之上加入测试。若 project.toml 声明了 targeted-test 会一并执行；未声明命令时内置直接跑测试（cargo test / npm test / swift test）。",
  },
  {
    value: "L3",
    shortTitle: "中阶验证（同 L2 集合）",
    title: "L3 · 中阶验证（同 L2 集合）",
    cap: "type-check、lint、targeted-test、test",
    desc: "引擎可执行的命令范围与 L2 相同；区别在计划语义：内核规定高风险任务（risk=high）的验证要求必须 ≥ L3，否则计划检查不通过。",
  },
  {
    value: "L4",
    shortTitle: "集成 / 形式化验证",
    title: "L4 · 集成 / 形式化验证",
    cap: "type-check、lint、test、integration-test、verify、model-check",
    desc: "额外纳入集成测试、验证脚本、TLC 等形式化验证能力（需在 .agent/project.toml 声明对应命令才会实际运行，内置默认不含集成/形式化命令）。",
  },
  {
    value: "L5",
    shortTitle: "最高等级交付把关",
    title: "L5 · 最高等级交付把关",
    cap: "type-check、lint、test、integration-test、verify、model-check",
    desc: "最高验证等级，能力范围与 L4 相同，适合发布前把关。若项目未在 project.toml 声明更多命令，内置实际执行的命令与 L2–L4 一致。",
  },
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
