/** Settings information architecture and pure formatting/validation helpers. */

export type SettingsSectionId =
  | "general"
  | "models"
  | "permissions"
  | "context"
  | "mcp"
  | "team"
  | "data";

export type SettingsSectionMeta = {
  id: SettingsSectionId;
  group: "基础" | "运行与连接" | "系统";
  label: string;
  icon: string;
  description: string;
  keywords: string;
};

export const SETTINGS_GROUP_ORDER: SettingsSectionMeta["group"][] = ["基础", "运行与连接", "系统"];

export const SETTINGS_SECTIONS: SettingsSectionMeta[] = [
  {
    id: "general",
    group: "基础",
    label: "通用",
    icon: "sliders-horizontal",
    description: "外观主题、输入体验、新手引导与工作区位置。",
    keywords: "主题 外观 浅色 深色 跟随系统 快捷键 提示 新手引导 工作区 项目 theme appearance",
  },
  {
    id: "models",
    group: "基础",
    label: "模型",
    icon: "cpu",
    description: "新对话的默认模型与思考程度，以及模型供应商与凭据。",
    keywords: "模型 默认模型 思考程度 provider 供应商 api key 凭据 base url model",
  },
  {
    id: "permissions",
    group: "运行与连接",
    label: "权限与安全",
    icon: "shield-check",
    description: "新对话的审批策略、命令沙箱边界，以及已记住的审批规则。",
    keywords: "审批 权限 安全 沙箱 sandbox allow ask readonly 白名单 总是允许 命令",
  },
  {
    id: "context",
    group: "运行与连接",
    label: "上下文与记忆",
    icon: "layers",
    description: "Context Mode、当前项目的本地索引与相关记忆入口。",
    keywords: "上下文 context mode 记忆 索引 压缩 token 预算 memory ctx",
  },
  {
    id: "mcp",
    group: "运行与连接",
    label: "MCP 服务器",
    icon: "terminal",
    description: "外部工具服务器的接入、启停与连接状态。",
    keywords: "mcp 服务器 插件 工具 stdio mcp.json server",
  },
  {
    id: "team",
    group: "运行与连接",
    label: "团队",
    icon: "users",
    description: "新建团队任务（Mission）的默认确认模式与并发上限。",
    keywords: "团队 mission 并发 并行 agent 确认模式 maxAgents team",
  },
  {
    id: "data",
    group: "系统",
    label: "数据与诊断",
    icon: "hard-drive",
    description: "存储位置与占用、运行环境检查和键盘快捷键。",
    keywords: "数据 存储 占用 诊断 日志 版本 快捷键 目录 关于 data doctor",
  },
];

export function isSettingsSectionId(value: string): value is SettingsSectionId {
  return SETTINGS_SECTIONS.some((s) => s.id === value);
}

/** Filters left-nav settings destinations by label, description or keywords. */
export function filterSettingsSections(query: string): SettingsSectionMeta[] {
  const q = query.trim().toLowerCase();
  if (!q) return SETTINGS_SECTIONS;
  return SETTINGS_SECTIONS.filter((s) =>
    `${s.label} ${s.description} ${s.keywords}`.toLowerCase().includes(q),
  );
}

export function groupSettingsSections(
  sections: SettingsSectionMeta[],
): { group: SettingsSectionMeta["group"]; items: SettingsSectionMeta[] }[] {
  return SETTINGS_GROUP_ORDER
    .map((group) => ({ group, items: sections.filter((s) => s.group === group) }))
    .filter((g) => g.items.length > 0);
}

export function formatBytes(bytes: number): string {
  const n = Number.isFinite(bytes) && bytes > 0 ? bytes : 0;
  if (n < 1024) return `${Math.round(n)} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(n < 10 * 1024 ? 1 : 0)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

/** Share of indexed bytes that stayed in the index instead of entering model context. */
export function contextSavedRatio(indexedBytes: number, returnedBytes: number): string {
  if (!Number.isFinite(indexedBytes) || indexedBytes <= 0) return "—";
  const ratio = Math.min(1, Math.max(0, returnedBytes / indexedBytes));
  return `${Math.round((1 - ratio) * 100)}%`;
}

export function parseArgsLines(text: string): string[] {
  return text.split("\n").map((line) => line.trim()).filter(Boolean);
}

/** Parses `KEY=VALUE` lines. Returns error text instead of silently dropping malformed entries. */
export function parseEnvLines(text: string): { env: Record<string, string>; error?: string } {
  const env: Record<string, string> = {};
  const lines = text.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const raw = lines[i].trim();
    if (!raw || raw.startsWith("#")) continue;
    const eq = raw.indexOf("=");
    if (eq <= 0) {
      return { env: {}, error: `第 ${i + 1} 行环境变量格式应为 KEY=VALUE` };
    }
    const key = raw.slice(0, eq).trim();
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(key)) {
      return { env: {}, error: `第 ${i + 1} 行环境变量名「${key}」无效（仅字母、数字、下划线，且不以数字开头）` };
    }
    env[key] = raw.slice(eq + 1);
  }
  return { env };
}

export type McpScope = "global" | "project";

export function validateMcpServerInput(input: {
  name: string;
  command: string;
  scope: string;
  hasProject: boolean;
}): string | null {
  const name = input.name.trim();
  if (!name) return "请填写服务器名称";
  if (name.length > 64 || /[\s/\\]/.test(name)) {
    return "名称须为 1–64 个字符，不能包含空白或路径分隔符";
  }
  if (!input.command.trim()) return "请填写启动命令 command";
  if (input.scope !== "global" && input.scope !== "project") return "请选择写入位置";
  if (input.scope === "project" && !input.hasProject) return "当前没有打开的项目，请选择写入全局 mcp.json";
  return null;
}

export const THEME_OPTIONS = [
  { value: "system", label: "跟随系统" },
  { value: "light", label: "浅色" },
  { value: "dark", label: "深色" },
];

export const DEFAULT_APPROVAL_POLICY_OPTIONS = [
  { value: "allow", title: "自动执行（allow）", description: "模型直接读写文件、运行命令；写操作仍受路径白名单与 hash 冲突保护。" },
  { value: "ask", title: "每次询问（ask）", description: "写文件与运行命令前弹出审批卡片，可逐次允许、拒绝或「总是允许」。" },
  { value: "readonly", title: "只读（readonly）", description: "禁止写文件与命令执行，只允许查看、检索和分析代码。" },
];

export const SANDBOX_TIER_OPTIONS = [
  { value: "workspace", title: "工作区保护（workspace，推荐）", description: "阻止 sudo/doas 提权与工作区外的绝对路径（允许 /tmp、/dev/null）。" },
  { value: "strict", title: "严格白名单（strict）", description: "另禁止网络工具，且命令必须在项目 .agent/project.toml 的 [[commands]] 内声明。" },
  { value: "off", title: "关闭额外沙箱（off）", description: "不做额外沙箱拦截；命令是否执行仍由上方审批策略控制。" },
];

export const MISSION_CONFIRM_MODE_OPTIONS = [
  { value: "key", title: "关键节点确认（key，默认）", description: "计划审批、回滚等关键人工门禁等待你确认，其余自动推进。" },
  { value: "auto", title: "全自动（auto）", description: "自动通过计划审批等人工门禁，按计划与策略连续执行。" },
  { value: "strict", title: "严格逐步确认（strict）", description: "每个配置的人工门禁都逐一等待确认，适合高风险任务。" },
];

export const MAX_AGENTS_OPTIONS = [
  { value: "1", label: "1" },
  { value: "2", label: "2" },
  { value: "3", label: "3（默认）" },
  { value: "4", label: "4" },
  { value: "6", label: "6" },
  { value: "8", label: "8" },
];
