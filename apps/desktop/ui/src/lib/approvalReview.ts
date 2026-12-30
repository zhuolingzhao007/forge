import type { MissionDetail, PendingApproval, PendingPlan, PendingQuestion } from "../types";
import { gateNameLabel, inboxKindLabel } from "../ui/format";

export type ReviewItem = {
  key: string;
  kind: "task" | "inbox" | "chat_plan" | "chat_tool" | "chat_question";
  shortTitle: string;
  shortSub: string;
  inboxId?: string;
  inboxKind?: string;
  proposalId?: string;
  isPlanApproval?: boolean;
  /** Failure items only. */
  actions?: ("retry" | "skip")[];
  tool?: string;
  path?: string;
  summary?: string;
  detail?: string;
  contextNote?: string;
  task?: {
    id: string;
    objective: string;
    writeScope: string[];
    readScope: string[];
    dependsOn: string[];
    risk: string;
    verifyLevel: number;
    contracts?: Record<string, unknown> | null;
  };
};

export function missionApprovalItems(m: MissionDetail): ReviewItem[] {
  const reviewInbox = m.inbox.filter((i) => {
    if (i.status !== "open") return false;
    if (["approval", "tool_approval", "plan_change", "triage", "env", "replan", "planner_error"].includes(i.kind)) {
      return true;
    }
    if (i.kind === "redteam" || i.kind === "escalation") {
      // Only surface when the bound review gate is actually waiting for a human decision,
      // so ApprovalReviewPanel never opens an empty card for unanswerable review inboxes.
      const gateId = (i.payload as Record<string, unknown>)?.gateId;
      return typeof gateId === "string" && m.gates.some((g) => g.id === gateId && g.status === "waiting_human");
    }
    return false;
  });
  const planInbox = reviewInbox.find(
    (i) => i.kind === "approval" && (i.payload as Record<string, unknown>)?.name === "plan_approval",
  );
  const out: ReviewItem[] = [];
  if (planInbox) {
    const tasks = m.tasks.filter((t) => !["stale", "superseded", "merged"].includes(t.status));
    for (const t of tasks) {
      out.push({
        key: "task:" + t.id,
        kind: "task",
        shortTitle: t.card.objective,
        shortSub: t.card.writeScope.join("、") || "只读 / 验证",
        inboxId: planInbox.id,
        inboxKind: "approval",
        isPlanApproval: true,
        task: {
          id: t.id,
          objective: t.card.objective,
          writeScope: t.card.writeScope || [],
          readScope: t.card.readScope || [],
          dependsOn: t.card.dependsOn || [],
          risk: t.risk || t.card.risk,
          verifyLevel: t.verifyLevel || t.card.verifyLevel,
          contracts: t.card.contracts,
        },
      });
    }
    for (const i of reviewInbox) {
      if (i.id !== planInbox.id) out.push(inboxToItem(i));
    }
    return out;
  }
  for (const i of reviewInbox) out.push(inboxToItem(i));
  return out;
}

export function chatPlanApprovalItems(plan: PendingPlan | null): ReviewItem[] {
  if (!plan) return [];
  return (plan.plan?.tasks || []).map((t, i) => ({
    key: "cptask:" + (t.localId || i),
    kind: "chat_plan",
    shortTitle: t.objective || "",
    shortSub: (t.writeScope || []).join("、"),
    contextNote: plan.plan?.objective ? `计划目标：${plan.plan.objective}` : undefined,
    task: {
      id: t.localId || `T${i + 1}`,
      objective: t.objective || "",
      writeScope: t.writeScope || [],
      readScope: [],
      dependsOn: t.dependsOn || [],
      risk: "",
      verifyLevel: 0,
    },
  }));
}

export function chatToolApprovalItems(ap: PendingApproval | null): ReviewItem[] {
  if (!ap) return [];
  return [{
    key: "cap:" + ap.id,
    kind: "chat_tool",
    shortTitle: `${ap.tool} ${ap.path || ""}`.trim(),
    shortSub: ap.summary || "",
    tool: ap.tool,
    path: ap.path,
    summary: ap.summary,
    detail: ap.detail || "",
  }];
}

export function chatQuestionApprovalItems(q: PendingQuestion | null): ReviewItem[] {
  if (!q) return [];
  return [{
    key: "cq:" + q.id,
    kind: "chat_question",
    shortTitle: q.question,
    shortSub: `${q.options.length} 个选项`,
  }];
}

function inboxToItem(i: MissionDetail["inbox"][number]): ReviewItem {
  const p = (i.payload || {}) as Record<string, unknown>;
  if (i.actions) {
    const reason = String(p.reason || "未提供原因");
    return {
      key: "inbox:" + i.id,
      kind: "inbox",
      shortTitle: p.taskId ? `${String(p.taskId)} 失败` : inboxKindLabel(i.kind),
      shortSub: reason,
      inboxId: i.id,
      inboxKind: i.kind,
      actions: i.actions,
      summary: reason,
      detail: JSON.stringify(p, null, 2),
    };
  }
  if (i.kind === "tool_approval") {
    return {
      key: "inbox:" + i.id,
      kind: "inbox",
      shortTitle: `${String(p.tool || "操作")} ${String(p.path || "")}`.trim(),
      shortSub: typeof p.summary === "string" ? p.summary : "",
      inboxId: i.id,
      inboxKind: i.kind,
      tool: String(p.tool || ""),
      path: String(p.path || ""),
      summary: typeof p.summary === "string" ? p.summary : "",
      detail: typeof p.detail === "string" ? p.detail : "",
    };
  }
  if (i.kind === "plan_change" || p.proposalId) {
    const prop = (p.proposal || {}) as Record<string, unknown>;
    return {
      key: "inbox:" + i.id,
      kind: "inbox",
      shortTitle: "计划调整：" + (typeof prop.reason === "string" ? prop.reason : String(p.reason || "变更范围")),
      shortSub: `提案 ${String(p.proposalId || "")}`,
      inboxId: i.id,
      inboxKind: i.kind,
      proposalId: String(p.proposalId || ""),
      summary: typeof p.reason === "string" ? p.reason : "",
      detail: JSON.stringify(prop, null, 2),
    };
  }
  if (i.kind === "redteam") {
    const uncertain = Array.isArray(p.uncertain) ? (p.uncertain as Record<string, unknown>[]) : [];
    const lines = uncertain.slice(0, 8).map((u, idx) => {
      const base = `${idx + 1}. [${String(u.kind || "attack")}] ${String(u.message || "未提供说明")}`;
      return u.repro ? `${base}\n   复现参考：${String(u.repro)}` : base;
    });
    const summary = uncertain[0] && uncertain[0].message ? String(uncertain[0].message) : "红队评审存在不确定项，请判断能否放行";
    return {
      key: "inbox:" + i.id,
      kind: "inbox",
      shortTitle: `红队评审：有 ${uncertain.length || 1} 项不确定项待判断`,
      shortSub: "批准将通过红队门禁；拒绝会终止当前阶段",
      inboxId: i.id,
      inboxKind: i.kind,
      summary,
      detail: lines.length > 0 ? lines.join("\n") : summary,
    };
  }
  if (i.kind === "escalation") {
    const esc = Array.isArray(p.escalations) ? (p.escalations as Record<string, unknown>[]) : [];
    const summary = esc[0] && esc[0].message ? String(esc[0].message) : "评审模型请求人工裁决";
    const lines = esc.map((e, idx) => `${idx + 1}. ${String(e.message || "需人工判断")}`);
    return {
      key: "inbox:" + i.id,
      kind: "inbox",
      shortTitle: "评审需要人工裁决",
      shortSub: "批准将通过当前评审门禁；拒绝将终止任务",
      inboxId: i.id,
      inboxKind: i.kind,
      summary,
      detail: lines.length > 0 ? lines.join("\n") : summary,
    };
  }
  const name = typeof p.name === "string" ? p.name : "";
  return {
    key: "inbox:" + i.id,
    kind: "inbox",
    shortTitle: name ? gateNameLabel(name) : gateNameLabel(i.kind),
    shortSub: typeof p.reason === "string" ? p.reason : "",
    inboxId: i.id,
    inboxKind: i.kind,
    summary: typeof p.reason === "string" ? p.reason : (name ? gateNameLabel(name) : i.kind),
    detail: JSON.stringify(p, null, 2),
  };
}
