import { signal } from "nsh";
import { t } from "../i18n";
import { api } from "../api";
import type { ApprovalRules } from "../types";
import type { StoreCore } from "./core";

/** Per-conversation approval memory rules (command prefixes + remembered actions). */
export function createApprovals(core: Pick<StoreCore, "setNotice" | "threadId">) {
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
        commandPrefixes: res.commandPrefixes || [],
        actions: res.actions || [],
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
      core.setNotice(t("chat.approvalRulesCleared"));
    } catch (err) {
      core.setNotice(t("error.clearApprovalMemoryFailed") + String(err));
    } finally {
      approvalRulesBusy.set(false);
    }
  };

  return { approvalRules, approvalRulesBusy, loadApprovalRules, clearApprovalRules };
}

export type ApprovalsState = ReturnType<typeof createApprovals>;
