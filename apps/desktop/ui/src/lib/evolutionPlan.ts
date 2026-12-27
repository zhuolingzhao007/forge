import type { CodePatch, CodePatchFile } from "../api/evolution";
import type { EvolutionProposal, JsonValue } from "../types";

/** Pure presentation/decision helpers for the Evolution Center closed loop. */

/** Local-first app: the person at the machine is the approver of every promotion. */
export const LOCAL_APPROVER = "本地用户";

export const DEFAULT_OVERRIDE_REASON = "人工审阅提案内容后采纳（未做对照实验）";

function patchFile(value: JsonValue): CodePatchFile {
  if (!value || typeof value !== "object" || Array.isArray(value)
    || typeof value.path !== "string" || !value.path.trim()
    || typeof value.content !== "string" || !value.content.trim()) {
    throw new Error("补丁中的每个文件都需要非空的 path 和 content");
  }
  const hash = value.expected_blake3 ?? value.expectedBlake3;
  if (hash != null && typeof hash !== "string") throw new Error("expected_blake3 必须是字符串");
  return { path: value.path, content: value.content, expected_blake3: hash ?? undefined };
}

/** Normalize pasted JSON to the bridge's flat files form before sending it. */
export function parseCodePatch(input: { summary?: string; codePatchText?: string; files?: CodePatchFile[] }): CodePatch {
  let summary = input.summary?.trim();
  let files: JsonValue | undefined = input.files;
  if (!files && input.codePatchText) {
    const parsed: JsonValue = JSON.parse(input.codePatchText);
    if (Array.isArray(parsed)) {
      files = parsed;
    } else if (parsed && typeof parsed === "object") {
      if (typeof parsed.summary === "string") summary ||= parsed.summary.trim();
      const patch = parsed.code_patch ?? parsed.codePatch;
      files = parsed.files ?? (patch && typeof patch === "object" && !Array.isArray(patch) ? patch.files : undefined);
    }
  }
  if (!Array.isArray(files) || !files.length) throw new Error("补丁需要至少一个文件，请检查 files 数组");
  const [first, ...rest] = files.map(patchFile);
  return { summary: summary || "手动提交的 Forge 源码补丁", files: [first, ...rest] };
}

export type ProposalActionMode = "direct" | "review" | "none";

export function proposalActionState(
  status: string,
  hasEvaluatedExperiment: boolean,
): { mode: ProposalActionMode; label: string } {
  if (status === "promoted" || status === "rejected" || status === "rolled_back") {
    return { mode: "none", label: "" };
  }
  if ((status === "eligible" || status === "awaiting_approval") && hasEvaluatedExperiment) {
    return { mode: "direct", label: "通过并生效" };
  }
  if (status === "inconclusive") {
    return { mode: "review", label: "实验无定论 · 审阅后采纳" };
  }
  return { mode: "review", label: "审阅后采纳" };
}

export type PromotionImpact = {
  consumer: string;
  where: string;
  detail: string;
  live: boolean;
};

/** Describes the REAL runtime consumer and scope of adopting a proposal. */
export function promotionImpact(
  proposal: Pick<EvolutionProposal, "target_kind" | "target_id" | "proposed_change">,
  currentProjectName?: string | null,
): PromotionImpact {
  if (proposal.proposed_change?.code_patch) {
    return {
      consumer: "Forge 自举代码补丁（promote_bundle 切换）",
      where: "隔离层编译产物与激活的 Forge RuntimeBundle（不是普通配置指针）",
      detail:
        "在隔离层应用源码补丁 → macOS Seatbelt 沙箱离线编译 → LabHarness 对照评测 → 人工确认激活 bundle。开发宿主会重新加载桌面源码，Rust 核心改动需重新构建客户端。",
      live: true,
    };
  }
  switch (proposal.target_kind) {
    case "knowledge": {
      const pid = proposal.proposed_change?.scope?.projectId;
      const isGlobal = pid === "global" || proposal.proposed_change?.scope?.scope === "global";
      return {
        consumer: "项目记忆 / 经验",
        where: isGlobal ? "全局所有项目（按提问相关性注入）" : `项目内（按提问相关性注入）`,
        detail: `写入或复用 1 条启用经验（相同规则自动去重，不重复堆叠）。按与当前提问的相关性参与注入，不是无视上下文的硬编码。`,
        live: true,
      };
    }
    case "skill":
      return {
        consumer: "技能覆盖（skills 目录）",
        where: "后续对话 / 团队对应阶段（非手动技能按 phases 自动注入）",
        detail: "把提案正文写入数据目录的同名技能覆盖；内置原文件不改，回滚会恢复原覆盖或内置。显式阶段技能优先于通配技能，不挤占默认技能。",
        live: true,
      };
    case "context_policy": {
      const budget = proposal.proposed_change?.config?.max_total_tokens;
      return {
        consumer: "上下文组装预算",
        where: "后续对话、团队规划与执行的上下文组装",
        detail: `将 max_total_tokens ${budget ? `调整为 ${budget}` : "按提案值调整"}（限制在 1500–32000 安全区间；只调上下文预算，不放宽审批或沙箱权限）。`,
        live: true,
      };
    }
    case "playbook":
      return {
        consumer: "项目记忆手册（Playbook）",
        where: "该项目的后续上下文组装（优先于零散经验）",
        detail: "把该项目激活的 Playbook 切到提案修订版；合并同类经验为结构化手册注入，回滚切回上一版。",
        live: true,
      };
    case "agent":
      return {
        consumer: "Agent 预设激活版本",
        where: `仅在使用 Agent「${proposal.target_id || "builtin:general"}」预设的运行中`,
        detail: "把该 Agent 的激活修订版切到候选版（instructions / skills / model_policy 随修订版生效）；未选该预设的对话不受影响。",
        live: true,
      };
    case "team":
      return {
        consumer: "团队模板激活版本",
        where: `按团队模板「${proposal.target_id || "-"}」实例化的运行`,
        detail: "激活团队模板的候选修订版（成员、角色与团队级策略参数随之生效）。",
        live: true,
      };
    case "workflow":
      return {
        consumer: "团队 Mission 流程模板与验证等级",
        where: "新建团队任务未指定 pipeline 时的默认流程模板；合并前验证等级门禁",
        detail:
          "pipeline 作为团队任务默认流程模板生效（显式指定仍优先）；min_verify_level 作用于合并前验证等级，只能升高不能降低。",
        live: true,
      };
    case "tool":
      return {
        consumer: "ToolGateway 工具参数",
        where: "普通对话与团队成员新会话的 ToolGateway",
        detail:
          "max_read_chars 调整 read_file 字符上限（2k–32k）；default_command_timeout_secs 调整命令默认超时（10–300s）。不改动 WritePolicy / 沙箱 / 审批策略。",
        live: true,
      };
    case "provider":
      return {
        consumer: "默认模型路由偏好",
        where: "未显式指定模型的对话与 Mission 执行选模型逻辑",
        detail:
          "preferred_model（provider::model）仅在属于设置中已配置模型时生效；显式选择的模型与 Agent model_policy 仍然优先。",
        live: true,
      };
    case "runtime_component":
      return {
        consumer: "团队并发执行参数",
        where: "Mission 调度与团队执行器",
        detail:
          "max_concurrency 收紧同时运行的子 agent 数量（限制在 1–16 且不超过团队 maxAgents 上限），只能收紧不放宽。",
        live: true,
      };
    default:
      return {
        consumer: proposal.target_kind,
        where: "未知",
        detail: "未知目标类型。",
        live: false,
      };
  }
}

export function summarizeSkipReasons(report: { skip_reasons?: { kind: string; reason: string }[] }): string {
  const reasons = report.skip_reasons ?? [];
  if (reasons.length === 0) return "";
  const counts: Record<string, number> = {};
  for (const r of reasons) {
    const key = String(r?.reason || "other");
    counts[key] = (counts[key] || 0) + 1;
  }
  const parts: string[] = [];
  if (counts.active_proposal) parts.push(`已有活跃提案 ${counts.active_proposal} 类`);
  if (counts.cooldown) parts.push(`冷却期/无新观测 ${counts.cooldown} 类`);
  if (counts.below_threshold) parts.push(`观测未达阈值 ${counts.below_threshold} 类`);
  if (counts.batch_limit) parts.push(`超单轮上限 ${counts.batch_limit} 类`);
  const other = reasons.length - parts.reduce((n, s) => n + (Number(s.match(/\d+/)?.[0] || 0)), 0);
  if (other > 0) parts.push(`其他 ${other} 类`);
  return parts.length > 0 ? ` · 跳过原因：${parts.join("、")}` : "";
}

export function experienceStatusLabel(status?: string | null): string {
  if (!status) return "";
  const map: Record<string, string> = {
    active: "已启用注入",
    promoted: "已启用注入",
    candidate: "候选未注入",
    validated: "已验证未启用",
    deprecated: "已停用注入",
  };
  return map[status] || status;
}
