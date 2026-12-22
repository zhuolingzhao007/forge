import { signal } from "nsh";
import { api } from "../api";
import type { ApprovalRules } from "../types";
import type { StoreCore } from "./core";

/** Per-conversation approval memory rules (command prefixes + remembered actions). */
export function createApprovals(core: StoreCore) {
  const approvalRules = signal<ApprovalRules>({ commandPrefixes: [], actions: [] });
  const approvalRulesBusy = signal(false);

  const loadApprovalRules = async (): Promise<void> => {
    const tid = core.threadId();
    if (!tid) {
      approvalRules.set({ commandPrefixes: [], actions: [] });
      return;
    }
    try {
      const res = await api("/thread/approvals", { threadId: tid });
      if (core.threadId() !== tid) return;
      approvalRules.set({
        commandPrefixes: (res.commandPrefixes || []) as string[],
        actions: (res.actions || []) as string[],
      });
    } catch {
      if (core.threadId() === tid) approvalRules.set({ commandPrefixes: [], actions: [] });
    }
  };

  const clearApprovalRules = async (): Promise<void> => {
    const tid = core.threadId();
    if (!tid || approvalRulesBusy()) return;
    approvalRulesBusy.set(true);
    try {
      await api("/thread/approvals", { threadId: tid, clear: true });
      if (core.threadId() === tid) approvalRules.set({ commandPrefixes: [], actions: [] });
      core.setNotice("已清除本对话记住的审批规则");
    } catch (err) {
      core.setNotice("清除审批记忆失败: " + String(err));
    } finally {
      approvalRulesBusy.set(false);
    }
  };

  return { approvalRules, approvalRulesBusy, loadApprovalRules, clearApprovalRules };
}

export type ApprovalsState = ReturnType<typeof createApprovals>;
