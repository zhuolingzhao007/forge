/** Settings information architecture and pure formatting/validation helpers. */
import { CONFIRM_MODE_GUIDE } from "./teamConcepts";

export const SETTINGS_GROUP_ORDER = ["基础", "扩展与记忆", "高级", "系统"] as const;
export type SettingsSectionId = (typeof SETTINGS_SECTIONS)[number]["id"];

export type SettingsSectionMeta = {
  id: SettingsSectionId;
  group: (typeof SETTINGS_GROUP_ORDER)[number];
  label: string;
  icon: string;
  description: string;
  keywords: string;
};

export const SETTINGS_SECTIONS = [
  {
    id: "general",
    group: "基础",
    label: "通用",
    icon: "sliders-horizontal",
    description: "外观主题、代码语法配色、输入体验、新手引导与工作区位置。",
    keywords: "主题 外观 浅色 深色 跟随系统 代码主题 语法 高亮 快捷键 提示 新手引导 工作区 项目 theme appearance syntax codeTheme",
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
    group: "基础",
    label: "权限与安全",
    icon: "shield-check",
    description: "新对话的审批策略、命令沙箱边界，以及已记住的审批规则。",
    keywords: "审批 权限 安全 沙箱 sandbox allow ask readonly 白名单 总是允许 命令",
  },
  {
    id: "team",
    group: "基础",
    label: "团队",
    icon: "users",
    description: "新建团队任务（Mission）的默认确认模式与并发上限。",
    keywords: "团队 mission 并发 并行 agent 确认模式 maxAgents team",
  },
  {
    id: "mcp",
    group: "扩展与记忆",
    label: "MCP 服务器",
    icon: "terminal",
    description: "外部工具服务器的接入、JSON 导入、启停与连接测试。",
    keywords: "mcp 服务器 插件 工具 stdio mcp.json server 导入 import json",
  },
  {
    id: "skills",
    group: "扩展与记忆",
    label: "技能",
    icon: "sparkles",
    description: "内置与自定义技能（Skills）的查看、编辑与触发方式。",
    keywords: "技能 skills skill 提示词 触发 phases manual slash",
  },
  {
    id: "memory",
    group: "扩展与记忆",
    label: "项目记忆",
    icon: "book-open",
    description: "仓库规则、项目知识、自动经验与 Playbook 记忆中心。",
    keywords: "记忆 知识 knowledge memory playbook 经验 experience 规则 claude.md agents.md",
  },
  {
    id: "context",
    group: "扩展与记忆",
    label: "上下文与索引",
    icon: "layers",
    description: "Context Mode 开关与当前项目的本地检索索引缓存。",
    keywords: "上下文 context mode 索引 压缩 token 预算 ctx context index",
  },
  {
    id: "evolution",
    group: "高级",
    label: "进化中心",
    icon: "refresh-cw",
    description: "观测浪费机会、进化候选提案、实验验证与晋升/回滚治理。",
    keywords: "进化 evolution 机会 opportunity 提案 proposal 实验 experiment 晋升 promote 回滚 rollback 上下文预算 context_policy",
  },
  {
    id: "lab",
    group: "高级",
    label: "实验发布",
    icon: "shield-check",
    description: "Forge 自身产物的候选构建、运行时包发布与版本回滚。",
    keywords: "实验室 lab 实验发布 候选 candidate 构建 build bundle 发布",
  },
  {
    id: "fabric",
    group: "高级",
    label: "虚拟工作层",
    icon: "folder",
    description: "Fabric 逻辑快照与虚拟层管理（非项目目录设置）。",
    keywords: "工作区 fabric 虚拟层 工作层 layer 快照 snapshot 物化 materialize 逻辑层",
  },
  {
    id: "cost",
    group: "系统",
    label: "用量与成本",
    icon: "cpu",
    description: "Token 用量、费用、缓存命中率与按请求推理明细。",
    keywords: "成本 cost 费用 token 用量 usage 缓存 cache 耗时 可观测 observability 浪费",
  },
  {
    id: "data",
    group: "系统",
    label: "数据与诊断",
    icon: "hard-drive",
    description: "存储位置与占用、运行环境检查和键盘快捷键。",
    keywords: "数据 存储 占用 诊断 日志 版本 快捷键 目录 关于 data doctor",
  },
] as const;

export function isSettingsSectionId(value: string): value is SettingsSectionId {
  return SETTINGS_SECTIONS.some((s) => s.id === value);
}

/** Filters left-nav settings destinations by label, description or keywords. */
export function filterSettingsSections(query: string): readonly SettingsSectionMeta[] {
  const q = query.trim().toLowerCase();
  if (!q) return SETTINGS_SECTIONS;
  return SETTINGS_SECTIONS.filter((s) =>
    `${s.label} ${s.description} ${s.keywords}`.toLowerCase().includes(q),
  );
}

export function groupSettingsSections(
  sections: readonly SettingsSectionMeta[],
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

type McpImportedServer = { command: string; args?: string[] | null; env?: Record<string, string> | null; enabled?: boolean };
export type McpImportConfig = Record<string, McpImportedServer> | { mcpServers: Record<string, McpImportedServer> };

export type McpImportValidation =
  | { ok: true; config: McpImportConfig; names: string[] }
  | { ok: false; error: string };

/** Validates pasted MCP JSON (`{"mcpServers": {...}}` or bare `{name: spec}` map) for stdio servers. */
export function validateMcpImportJson(text: string): McpImportValidation {
  if (!text.trim()) return { ok: false, error: "请粘贴 MCP 配置 JSON" };
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    try {
      // macOS multiline inputs and rich-text docs substitute curly quotes for ".
      parsed = JSON.parse(text.replace(/[“”]/g, '"'));
    } catch {
      return { ok: false, error: "JSON 格式无效，请检查括号与引号" };
    }
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return { ok: false, error: "JSON 根节点必须是对象" };
  }
  const root = parsed as Record<string, unknown>;
  let map: Record<string, unknown>;
  if ("mcpServers" in root) {
    const ms = root.mcpServers;
    if (typeof ms !== "object" || ms === null || Array.isArray(ms)) {
      return { ok: false, error: "mcpServers 必须是对象" };
    }
    map = ms as Record<string, unknown>;
  } else {
    map = root;
  }
  const names = Object.keys(map);
  if (names.length === 0) return { ok: false, error: "JSON 中没有可导入的 MCP 服务器" };
  const entries: [string, McpImportedServer][] = [];
  for (const name of names) {
    if (!name || name.length > 64 || /[\s/\\]/.test(name)) {
      return { ok: false, error: `服务器名称「${name}」无效（1–64 个字符，不能包含空白或路径分隔符）` };
    }
    const spec = map[name];
    if (typeof spec !== "object" || spec === null || Array.isArray(spec)) {
      return { ok: false, error: `服务器 ${name} 的配置必须是对象` };
    }
    const cmd = "command" in spec ? spec.command : undefined;
    if (typeof cmd !== "string" || !cmd.trim()) {
      return {
        ok: false,
        error: "url" in spec
          ? `MCP 服务器 ${name} 使用 url（HTTP/SSE），当前仅支持 stdio（command/args/env）`
          : `MCP 服务器 ${name} 缺少 command（当前仅支持 stdio）`,
      };
    }
    entries.push([name, { ...spec, command: cmd }]);
  }
  const servers = Object.fromEntries(entries);
  const config = "mcpServers" in root ? { ...root, mcpServers: servers } : servers;
  return { ok: true, config, names };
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

export const MISSION_CONFIRM_MODE_OPTIONS = CONFIRM_MODE_GUIDE.map((m) => ({
  value: m.value,
  title: m.value === "key" ? `${m.title}（默认）` : m.title,
  description: m.desc,
}));

export const MAX_AGENTS_OPTIONS = [
  { value: "1", label: "1" },
  { value: "2", label: "2" },
  { value: "3", label: "3（默认）" },
  { value: "4", label: "4" },
  { value: "6", label: "6" },
  { value: "8", label: "8" },
];
