import type { EvolutionExperiment, EvolutionProposal, EvolutionSampleRecord } from "../types";

export type EvolutionLevelId = "L1" | "L2" | "L3" | "L4" | "L5";

export interface LevelMeta {
  id: EvolutionLevelId;
  title: string;
  shortTitle: string;
  whatChanges: string;
  whereItTakesEffect: string;
  howToVerify: string;
  targetKinds: string[];
}

export const EVOLUTION_LEVELS: LevelMeta[] = [
  {
    id: "L1",
    title: "经验 / 知识 / Playbook",
    shortTitle: "经验知识",
    whatChanges: "把重复踩坑与成功经验提炼成经验规则、项目知识或编译后的 Playbook 手册。",
    whereItTakesEffect: "晋升写入 experiences / knowledge_items / Playbook 指针后，在下一轮对话与团队 planner/worker 的上下文简报（context_brief）中真实注入；Knowledge 默认项目级 scope。",
    howToVerify: "用详情页「真实回放对照」跑 baseline vs candidate 会话，或在「已采纳」中看实际注入运行次数与前后观测率。",
    targetKinds: ["knowledge", "playbook"],
  },
  {
    id: "L2",
    title: "技能 / 流程 SOP / 上下文策略",
    shortTitle: "技能与 SOP",
    whatChanges: "技能指令与触发阶段（Skill）、团队默认流程模板与最低验证等级（Workflow）、上下文预算（ContextPolicy）。",
    whereItTakesEffect: "Skill 按阶段/Agent 自动注入（显式 phases 优先于通配）；Workflow 作用于新建团队 Mission 默认 pipeline 与合并前验证等级（只升不降）；ContextPolicy 作用于 context_budget。",
    howToVerify: "点击提案内「运行真实回放对照实验」：自动在隔离 fixture 跑真实 Pi 会话 + 独立检查脚本，自动写样本并比较。",
    targetKinds: ["skill", "workflow", "context_policy"],
  },
  {
    id: "L3",
    title: "Agent / 模型路由 / 团队拓扑",
    shortTitle: "Agent 与路由",
    whatChanges: "Agent 的 instructions、skills、tools、model_policy 或默认模型路由偏好（provider）与团队模板（team）。",
    whereItTakesEffect: "Agent 晋升调用 AgentRegistry.activate_revision 激活新 AgentRevision，作用于 /run 的 agent 预设与团队任务；provider.preferred_model 在未显式指定模型且属于已配置模型列表时作为默认模型生效。",
    howToVerify: "运行真实回放对照；采纳后在对应 Agent / Mission 中运行一次任务，确认模型与工具集按新 revision 生效。",
    targetKinds: ["agent", "provider", "team"],
  },
  {
    id: "L4",
    title: "工具 / 运行时参数",
    shortTitle: "运行时参数",
    whatChanges: "非安全参数：read_file 字符上限与命令默认超时（Tool）、并发上限 max_concurrency（RuntimeComponent）。",
    whereItTakesEffect: "ToolGateway 在 chat/Mission/CLI 会话构造时读取 tool 配置并 clamp 到 2k–32k 字符 / 10–300s；Mission runner 调度读取 max_concurrency 收紧并发。绝不改变 WritePolicy、SandboxTier 或审批策略。",
    howToVerify: "运行真实回放对照；采纳后观察读取截断阈值或并发 worker 数变化。",
    targetKinds: ["tool", "runtime_component"],
  },
  {
    id: "L5",
    title: "自举代码改造（Forge 更新 Forge）",
    shortTitle: "自举代码",
    whatChanges: "携带真实 Forge 源码补丁（code_patch.files）的改造方案，全程只在隔离层应用，绝不动你的实时工作区。",
    whereItTakesEffect: "隔离 VirtualWorkspace 应用补丁 → macOS Seatbelt 沙箱离线编译 forge 二进制（BLAKE3 记录）→ LabHarness 独立对照评测 → 人工确认后 promote_bundle 切指针。",
    howToVerify: "看沙箱构建退出码（0）与基线/候选契约通过率；激活后新启动 forge CLI 进程与新 Pi 会话立即用新版本，回滚一键切回。",
    targetKinds: ["code_patch"],
  },
];

export function isCodePatchProposal(p: Pick<EvolutionProposal, "proposed_change">): boolean {
  return Boolean(p && p.proposed_change && typeof p.proposed_change === "object" && (p.proposed_change as Record<string, unknown>).code_patch);
}

export function proposalCodePatch(p: Pick<EvolutionProposal, "proposed_change">): Record<string, unknown> | null {
  const raw = (p.proposed_change as Record<string, unknown> | undefined)?.code_patch;
  return raw && typeof raw === "object" ? (raw as Record<string, unknown>) : null;
}

export function levelForProposal(p: Pick<EvolutionProposal, "target_kind" | "proposed_change">): EvolutionLevelId {
  if (isCodePatchProposal(p)) return "L5";
  for (const lvl of EVOLUTION_LEVELS) {
    if (lvl.targetKinds.includes(p.target_kind)) return lvl.id;
  }
  return "L1";
}

export function levelMeta(id: EvolutionLevelId): LevelMeta {
  return EVOLUTION_LEVELS.find((l) => l.id === id) || EVOLUTION_LEVELS[0];
}

export function proposalMatchesLevel(p: Pick<EvolutionProposal, "target_kind" | "proposed_change">, filter: EvolutionLevelId | "all"): boolean {
  if (filter === "all") return true;
  return levelForProposal(p) === filter;
}

export function targetEffectDescription(targetKind: string, proposedChange?: Record<string, unknown>): string {
  if (proposedChange && proposedChange.code_patch) {
    return levelMeta("L5").whereItTakesEffect;
  }
  switch (targetKind) {
    case "knowledge":
      return "对话与团队上下文的「记忆/经验」注入区（默认本项目，可选全局）";
    case "playbook":
      return "上下文简报优先注入的「生效操作手册（Playbook）」区";
    case "skill":
      return "按阶段或 Agent 自动注入的技能列表（显式阶段优先），或 /技能id 手动调用";
    case "workflow":
      return "团队任务（Mission）未指定时的默认流程模板 pipeline + 合并前最低验证等级（只升不降）";
    case "context_policy":
      return "对话与团队组装上下文时的预算上限 context_budget（max_total_tokens）";
    case "agent":
      return "激活该 Agent 的新 AgentRevision（instructions/skills/tools/model_policy），作用于选该 Agent 的对话与团队";
    case "provider":
      return "未显式指定模型时的默认模型偏好（仅限设置里已配置的模型）";
    case "team":
      return "团队模板新实例化的成员编排与模型偏好（TeamService.activate_revision）";
    case "tool":
      return "所有会话 ToolGateway 的 read_file 输出字符上限（2k–32k）与命令默认超时（10–300s）";
    case "runtime_component":
      return "Mission 调度并发上限（max_concurrency，只收紧不放宽 maxAgents）";
    default:
      return "晋升后写入对应运行时策略指针并在下一轮运行读取";
  }
}

export interface VariantStats {
  runs: number;
  passed: number;
  passRate: number;
  avgDurationMs: number;
}

export interface ExperimentComparisonView {
  experimentId: string;
  status: string;
  kind: string;
  hasSamples: boolean;
  baseline: VariantStats;
  candidate: VariantStats;
}

function statsOf(rows: EvolutionSampleRecord[]): VariantStats {
  const n = rows.length;
  if (n === 0) return { runs: 0, passed: 0, passRate: 0, avgDurationMs: 0 };
  const passed = rows.filter((r) => Boolean(r.task_success)).length;
  const avg = rows.reduce((acc, r) => acc + Number(r.duration_ms || 0), 0) / n;
  return { runs: n, passed, passRate: passed / n, avgDurationMs: Math.round(avg) };
}

/** Pick the most recent experiment that has real samples and summarize baseline vs candidate. */
export function bestComparisonForProposal(
  proposalId: string,
  experiments: EvolutionExperiment[],
  sampleMap: Record<string, EvolutionSampleRecord[]>,
): ExperimentComparisonView | null {
  const related = experiments
    .filter((e) => e.proposal_id === proposalId)
    .slice()
    .sort((a, b) => Number(b.created_at || 0) - Number(a.created_at || 0));
  for (const exp of related) {
    const samples = sampleMap[exp.id] || [];
    if (samples.length === 0) continue;
    const b = samples.filter((s) => s.variant_id === "baseline");
    const c = samples.filter((s) => s.variant_id === "candidate");
    const kind = exp.specification ? String(exp.specification.kind || "manual") : "manual";
    return {
      experimentId: exp.id,
      status: exp.status,
      kind,
      hasSamples: b.length > 0 || c.length > 0,
      baseline: statsOf(b),
      candidate: statsOf(c),
    };
  }
  return null;
}
