/** Settings information architecture and pure formatting/validation helpers. */
import { CONFIRM_MODE_GUIDE } from "./teamConcepts";
import { allowedSettingsSections } from "./scope";
import { t, msgKey, type MessageKey } from "../i18n";

export const SETTINGS_GROUP_ORDER = [msgKey("common.basics"), msgKey("settings.extensionsMemory"), msgKey("common.advanced"), msgKey("common.system")] as const;
export type SettingsSectionId = (typeof SETTINGS_SECTIONS)[number]["id"];

export type SettingsSectionMeta = {
  id: SettingsSectionId;
  group: (typeof SETTINGS_GROUP_ORDER)[number];
  label: MessageKey;
  icon: string;
  description: MessageKey;
  keywords: string;
};

export const SETTINGS_SECTIONS = [
  {
    id: "general",
    group: msgKey("common.basics"),
    label: msgKey("settings.general"),
    icon: "sliders-horizontal",
    description: msgKey("settings.appearanceSectionDesc"),
    keywords: "主题 外观 浅色 深色 跟随系统 代码主题 语法 高亮 快捷键 提示 新手引导 工作区 项目 theme appearance syntax codeTheme 语言 language english 英文 中文",
  },
  {
    id: "models",
    group: msgKey("common.basics"),
    label: msgKey("common.model"),
    icon: "cpu",
    description: msgKey("settings.models.defaultModelDesc"),
    keywords: "模型 默认模型 思考程度 provider 供应商 api key 凭据 base url model",
  },
  {
    id: "permissions",
    group: msgKey("common.basics"),
    label: msgKey("settings.permissionsSecurity"),
    icon: "shield-check",
    description: msgKey("settings.approvalSandboxDesc"),
    keywords: "审批 权限 安全 沙箱 sandbox allow ask readonly 白名单 总是允许 命令",
  },
  {
    id: "team",
    group: msgKey("common.basics"),
    label: msgKey("common.team"),
    icon: "users",
    description: msgKey("settings.mission.newDefaultsDesc"),
    keywords: "团队 mission 并发 并行 agent 确认模式 maxAgents team",
  },
  {
    id: "mcp",
    group: msgKey("settings.extensionsMemory"),
    label: msgKey("settings.mcpServers"),
    icon: "terminal",
    description: msgKey("settings.mcpSectionDesc"),
    keywords: "mcp 服务器 插件 工具 stdio mcp.json server 导入 import json",
  },
  {
    id: "skills",
    group: msgKey("settings.extensionsMemory"),
    label: msgKey("skills.title"),
    icon: "sparkles",
    description: msgKey("skills.pageDesc"),
    keywords: "技能 skills skill 提示词 触发 phases manual slash",
  },
  {
    id: "memory",
    group: msgKey("settings.extensionsMemory"),
    label: msgKey("knowledge.projectMemory"),
    icon: "book-open",
    description: msgKey("knowledge.hubDesc"),
    keywords: "记忆 知识 knowledge memory playbook 经验 experience 规则 claude.md agents.md",
  },
  {
    id: "context",
    group: msgKey("settings.extensionsMemory"),
    label: msgKey("settings.contextAndIndexing"),
    icon: "layers",
    description: msgKey("settings.contextModeDescToggle"),
    keywords: "上下文 context mode 索引 压缩 token 预算 ctx context index",
  },
  {
    id: "evolution",
    group: msgKey("common.advanced"),
    label: msgKey("evolution.centerTitle"),
    icon: "refresh-cw",
    description: msgKey("evolution.overviewDesc"),
    keywords: "进化 evolution 机会 opportunity 提案 proposal 实验 experiment 晋升 promote 回滚 rollback 上下文预算 context_policy",
  },
  {
    id: "lab",
    group: msgKey("common.advanced"),
    label: msgKey("lab.experimentalReleasesTitle"),
    icon: "shield-check",
    description: msgKey("lab.releasesDesc"),
    keywords: "实验室 lab 实验发布 候选 candidate 构建 build bundle 发布",
  },
  {
    id: "fabric",
    group: msgKey("common.advanced"),
    label: msgKey("project.virtualLayersTitle"),
    icon: "folder",
    description: msgKey("settings.fabricLayersDesc"),
    keywords: "工作区 fabric 虚拟层 工作层 layer 快照 snapshot 物化 materialize 逻辑层",
  },
  {
    id: "cost",
    group: msgKey("common.system"),
    label: msgKey("nav.usageCost"),
    icon: "cpu",
    description: msgKey("cost.usageDetailsDesc"),
    keywords: "成本 cost 费用 token 用量 usage 缓存 cache 耗时 可观测 observability 浪费",
  },
  {
    id: "data",
    group: msgKey("common.system"),
    label: msgKey("settings.dataDiagnostics"),
    icon: "hard-drive",
    description: msgKey("settings.storageRuntimeDesc"),
    keywords: "数据 存储 占用 诊断 日志 版本 快捷键 目录 关于 data doctor",
  },
] as const;

export function isSettingsSectionId(value: string): value is SettingsSectionId {
  return SETTINGS_SECTIONS.some((s) => s.id === value);
}

/** Filters left-nav settings destinations by scope stage, then label/description/keywords. */
export function filterSettingsSections(query: string, scope: unknown = "full"): readonly SettingsSectionMeta[] {
  const allowed = allowedSettingsSections(scope);
  const scoped = SETTINGS_SECTIONS.filter((s) => allowed.includes(s.id));
  const q = query.trim().toLowerCase();
  if (!q) return scoped;
  return scoped.filter((s) =>
    `${t(s.label)} ${t(s.description)} ${s.keywords}`.toLowerCase().includes(q),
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
      return { env: {}, error: t("settings.envFormatError", { line: i + 1 }) };
    }
    const key = raw.slice(0, eq).trim();
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(key)) {
      return { env: {}, error: t("error.invalidEnvName", { line: i + 1, key }) };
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
  if (!name) return t("settings.serverNameRequired");
  if (name.length > 64 || /[\s/\\]/.test(name)) {
    return t("settings.nameRuleHint");
  }
  if (!input.command.trim()) return t("settings.commandRequiredHint");
  if (input.scope !== "global" && input.scope !== "project") return t("common.chooseWriteTarget");
  if (input.scope === "project" && !input.hasProject) return t("settings.noProjectMcpHint");
  return null;
}

type McpImportedServer = { command: string; args?: string[] | null; env?: Record<string, string> | null; enabled?: boolean };
export type McpImportConfig = Record<string, McpImportedServer> | { mcpServers: Record<string, McpImportedServer> };

export type McpImportValidation =
  | { ok: true; config: McpImportConfig; names: string[] }
  | { ok: false; error: string };

/** Validates pasted MCP JSON (`{"mcpServers": {...}}` or bare `{name: spec}` map) for stdio servers. */
export function validateMcpImportJson(text: string): McpImportValidation {
  if (!text.trim()) return { ok: false, error: t("settings.pasteMcpJsonPlaceholder") };
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    try {
      // macOS multiline inputs and rich-text docs substitute curly quotes for ".
      parsed = JSON.parse(text.replace(/[“”]/g, '"'));
    } catch {
      return { ok: false, error: t("error.invalidJsonFormat") };
    }
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return { ok: false, error: t("error.jsonRootNotObject") };
  }
  const root = parsed as Record<string, unknown>;
  let map: Record<string, unknown>;
  if ("mcpServers" in root) {
    const ms = root.mcpServers;
    if (typeof ms !== "object" || ms === null || Array.isArray(ms)) {
      return { ok: false, error: t("error.mcpServersMustBeObject") };
    }
    map = ms as Record<string, unknown>;
  } else {
    map = root;
  }
  const names = Object.keys(map);
  if (names.length === 0) return { ok: false, error: t("error.noMcpInJson") };
  const entries: [string, McpImportedServer][] = [];
  for (const name of names) {
    if (!name || name.length > 64 || /[\s/\\]/.test(name)) {
      return { ok: false, error: t("settings.mcpInvalidServerName", { name }) };
    }
    const spec = map[name];
    if (typeof spec !== "object" || spec === null || Array.isArray(spec)) {
      return { ok: false, error: t("error.serverConfigNotObject", { name }) };
    }
    const cmd = "command" in spec ? spec.command : undefined;
    if (typeof cmd !== "string" || !cmd.trim()) {
      return {
        ok: false,
        error: "url" in spec
          ? t("error.mcpUrlUnsupported", { name })
          : t("error.mcpMissingCommand", { name }),
      };
    }
    entries.push([name, { ...spec, command: cmd }]);
  }
  const servers = Object.fromEntries(entries);
  const config = "mcpServers" in root ? { ...root, mcpServers: servers } : servers;
  return { ok: true, config, names };
}

export const THEME_OPTIONS = [
  { value: "system", label: msgKey("settings.followSystem") },
  { value: "light", label: msgKey("settings.appearance.lightTheme") },
  { value: "dark", label: msgKey("settings.themeDark") },
];

export const DEFAULT_APPROVAL_POLICY_OPTIONS = [
  { value: "allow", title: msgKey("settings.autoExecuteAllow"), description: msgKey("settings.directWriteModeDesc") },
  { value: "ask", title: msgKey("settings.askEveryTime"), description: msgKey("settings.approvalPromptDesc") },
  { value: "readonly", title: msgKey("common.readOnlyLabel"), description: msgKey("settings.readOnlyDesc") },
];

export const SANDBOX_TIER_OPTIONS = [
  { value: "workspace", title: msgKey("settings.workspaceProtectionLabel"), description: msgKey("settings.sudoBlockDesc") },
  { value: "strict", title: msgKey("settings.strictAllowlist"), description: msgKey("settings.sandboxNetworkNote") },
  { value: "off", title: msgKey("settings.disableExtraSandbox"), description: msgKey("settings.sandboxHint") },
];

export const MISSION_CONFIRM_MODE_OPTIONS = CONFIRM_MODE_GUIDE.map((m) => ({
  value: m.value,
  title: m.value === "key" ? msgKey("settings.approval.keyCheckpoints") : m.title,
  description: m.desc,
}));

export const MAX_AGENTS_OPTIONS = [
  { value: "1", label: "1" },
  { value: "2", label: "2" },
  { value: "3", label: msgKey("settings.threeDefault") },
  { value: "4", label: "4" },
  { value: "6", label: "6" },
  { value: "8", label: "8" },
];
