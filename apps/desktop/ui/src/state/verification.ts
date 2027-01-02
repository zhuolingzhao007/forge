import { api } from "../api";
import { t } from "../i18n";
import type { Project, VerificationItem } from "../types";
import type { StoreCore } from "./core";
import type { TimelineCommands } from "./conversation";

let latestVerifyToken = 0;

/** Shared sequence so an older slow check never overwrites a newer one (auto L1 vs manual L2). */
export const nextVerifyToken = () => {
  latestVerifyToken += 1;
  return latestVerifyToken;
};

export const isLatestVerifyToken = (token: number) => token === latestVerifyToken;

export async function verifyRun(project: Project, runId: string, level: string): Promise<VerificationItem> {
  const res = await api("/verify", { projectId: project.id, workspace: project.root, run_id: runId, level });
  const result = res.result || {};
  return {
    outcome: result.outcome || "inconclusive",
    level: res.level || String(result.executed_level || level).toUpperCase(),
    result,
  };
}

/** Manual verification from a turn's own card: updates that turn and the right inspector, never navigates away. */
type VerificationContext = Pick<StoreCore,
  "project" | "turns" | "selectedRun" | "verifyBusy" | "verifyTurnId" | "verification" | "setNotice"
>;

export function createVerification(core: VerificationContext, viewVersion: () => number, conversation: Pick<TimelineCommands, "recordVerification">) {
  let verifyRequestSeq = 0;
  const runTurnVerify = async (turnId: string, level: string) => {
    const p = core.project();
    const turn = core.turns().find((t) => t.id === turnId);
    const runId = turn?.runId || core.selectedRun() || "";
    if (!p || !turn || !runId || core.verifyBusy()) return;
    const view = viewVersion();
    const token = nextVerifyToken();
    const stillMatches = () => viewVersion() === view && core.project()?.id === p.id && isLatestVerifyToken(token);
    const requestId = ++verifyRequestSeq;
    core.verifyBusy.set(true);
    core.verifyTurnId.set(turnId);
    core.setNotice("");
    try {
      const item = await verifyRun(p, runId, level);
      if (!stillMatches()) return;
      conversation.recordVerification(turnId, runId, item);
      core.verification.update((list) => [...list, item]);
    } catch (err) {
      if (stillMatches()) core.setNotice(t("error.verificationFailed") + String(err));
    } finally {
      if (requestId === verifyRequestSeq) {
        core.verifyBusy.set(false);
        core.verifyTurnId.set(null);
      }
    }
  };

  return { runTurnVerify };
}
