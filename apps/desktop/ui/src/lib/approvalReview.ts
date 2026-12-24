import type { MissionDetail, PendingApproval, PendingPlan, PendingQuestion } from "../types";
import { gateNameLabel } from "../ui/format";

export type ReviewItem = {
  key: string;
  kind: "task" | "inbox" | "chat_plan" | "chat_tool" | "chat_question";
  shortTitle: string;
  shortSub: string;
  inboxId?: string;
  inboxKind?: string;
  proposalId?: string;
  isPlanApproval?: boolean;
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
    return ["approval", "tool_approval", "plan_change"].includes(i.kind);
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
