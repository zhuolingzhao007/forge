/**
 * Single source of truth for Team (Mission) concepts that are easy to confuse:
 * - Pipeline templates (流程模板: quick / standard / full / bugfix / refactor) — which stages run.
 * - Confirmation mode (确认频率: key / auto / strict) & Autonomy (自治度 L0–L4) — how much runs without human gates.
 * - Verification levels (验证等级 L1–L5) — which VerificationEngine capability checks run; and task verifyLevel notes.
 *
 * All descriptions are verified against crates/forge-mission (pipeline.rs, service.rs, plan.rs, redteam.rs, learning.rs),
 * crates/forge-verification and crates/forge-provider-sdk.
 */

export type PipelineGuideItem = {
  id: string;
  label: string;
  summary: string;
  flow: string;
  bestFor: string;
};

export const PIPELINE_GUIDE: PipelineGuideItem[] = [
  {
    id: "quick",
    label: "快速",
    summary: "跳过独立验证阶段，出计划后直接并行实现并交付，链路最短。",
    flow: "计划 → 执行 → 交付",
    bestFor: "小改动、目标一句话能说清、希望尽快拿到结果的任务。",
  },
  {
    id: "standard",
    label: "标准",
    summary: "通用默认流程：在快速之上增加独立的「验证」阶段，统一检查任务合并与验收。",
    flow: "计划 → 执行 → 验证 → 交付",
    bestFor: "大多数常规功能开发或中等规模修改。",
  },
  {
    id: "full",
    label: "完整",
    summary: "先确认需求再规划，验证交付后自动复盘沉淀经验，阶段最完整、周期最长。",
    flow: "需求 → 计划 → 执行 → 验证 → 交付 → 复盘",
    bestFor: "需求较模糊、跨模块或范围较大的复杂任务。",
  },
  {
    id: "bugfix",
    label: "修复",
    summary: "先复现缺陷确认现象，再修改并验证；不走交付与复盘阶段。",
    flow: "复现 → 执行 → 验证",
    bestFor: "明确的 Bug、报错、失败或崩溃修复。",
  },
  {
    id: "refactor",
    label: "重构",
    summary: "动手前先建立基线检查作护栏，再制定计划、执行重构并验证对比。",
    flow: "基线 → 计划 → 执行 → 验证",
    bestFor: "不改变外部行为、调整内部结构或代码整理。",
  },
];

export function pipelineGuide(id: string): PipelineGuideItem {
  return PIPELINE_GUIDE.find((p) => p.id === id) || PIPELINE_GUIDE[1];
}

export type ConfirmModeGuideItem = {
  value: "auto" | "key" | "strict";
  title: string;
  badge?: string;
  autoLevel: number;
  desc: string;
};

export const CONFIRM_MODE_GUIDE: ConfirmModeGuideItem[] = [
  {
    value: "key",
    title: "关键节点确认",
    badge: "推荐",
    autoLevel: 1,
    desc: "首次计划审批由你确认；你批准过一次计划后，后续计划审批与验收确认自动推进，计划被拒修改时会再次请你确认。",
  },
  {
    value: "auto",
    title: "全自动执行",
    badge: "省心",
    autoLevel: 3,
    desc: "自动通过所有人工门禁（含计划审批），按流水线连续推进，遇到无法自愈的异常或预算上限才找你。",
  },
  {
    value: "strict",
    title: "逐步确认",
    autoLevel: 0,
    desc: "每一个配置的人工门禁（需求确认、计划审批、验收确认）都逐一等你手动通过后再继续。",
  },
];

export type AutonomyGuideItem = {
  level: number;
  title: string;
  summary: string;
};

export const AUTONOMY_GUIDE: AutonomyGuideItem[] = [
  {
    level: 0,
    title: "L0 · 最低自治",
    summary: "对应「逐步确认」。人工门禁逐一等人通过；宿主重启导致中断后保持暂停，等你手动恢复；计划调整不自动批准。",
  },
  {
    level: 1,
    title: "L1 · 关键节点自治",
    summary: "对应「关键节点确认」（默认）。首次计划由人把关；重启中断后同样保持暂停；计划外调整仍需审批。",
  },
  {
    level: 2,
    title: "L2 · 自动恢复自治",
    summary: "新增自动能力：重启中断后自动恢复执行；不增删带验收标准任务、写范围在允许范围内的计划调整可自动批准（若未指定确认频率，默认映射为「全自动」）。",
  },
  {
    level: 3,
    title: "L3 · 高自治（含红队）",
    summary: "对应「全自动执行」。含 L2 的自动恢复与计划调整能力，并在验证阶段默认开启红队评审；也是自动触发器允许的最高自治度。",
  },
  {
    level: 4,
    title: "L4 · 最高档（禁自触发）",
    summary: "包含 L3 的自动推进能力，但内核禁止用于自动触发器自派生新任务（上限 L3），避免无人监管的自我派生。",
  },
];

export function autonomyGuide(level: number): AutonomyGuideItem {
  return AUTONOMY_GUIDE.find((a) => a.level === level) || AUTONOMY_GUIDE[0];
}

export function autonomyShortLabel(level: number): string {
  return `自治 L${level}`;
}

/** Short note shown under task-card verifyLevel chips. */
export const TASK_VERIFY_NOTE_SHORT =
  "验证要求 L1–L5 是计划为该任务声明的期望深度：当前用于计划合法性校验（高风险任务必须 ≥ L3），单个任务完成后不会自动按此级别调用验证引擎；团队的实际验证在流水线的「验证」阶段统一把关（手动分级验证可在「验证」页运行）。";

export const GATE_FLOW_NOTE =
  "计划阶段固定跑「计划检查」，中风险及以上加「架构评审」，再进入「计划审批」；验证阶段跑「任务完成校验」、满足条件时的「红队评审」和「验收确认」。哪些门禁停下来等你确认，由「确认频率」决定。";

export const VERIFY_RULES_NOTE =
  "优先执行 .agent/project.toml 中 [[commands]] 声明对应 capability 的命令，未声明时用内置语言命令；[[verification.rules]] 可按变更文件路径强制抬升最低等级（如契约文件 → L4）。";
