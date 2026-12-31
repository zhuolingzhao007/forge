import { api } from "../api";
import { t } from "../i18n";
import type { Project, VerificationItem } from "../types";
import type { StoreCore } from "./core";

export async function verifyRun(project: Project, runId: string, level: string): Promise<VerificationItem> {
  const res = await api("/verify", { projectId: project.id, workspace: project.root, run_id: runId, level });
  const result = res.result || {};
  return {
    outcome: result.outcome || "inconclusive",
    level: res.level || String(result.executed_level || level).toUpperCase(),
    result,
  };
}

export function createVerification(core: StoreCore, viewVersion: () => number) {
  let verifyRequestSeq = 0;
  const runVerify = async (level: string) => {
    const p = core.project();
    if (!p) return;
    const runId = core.selectedRun() || "";
    const view = viewVersion();
    const stillMatches = () =>
      viewVersion() === view && core.project()?.id === p.id && (core.selectedRun() || "") === runId;
    const requestId = ++verifyRequestSeq;
    core.verifyBusy.set(true);
    core.setNotice("");
    try {
      const item = await verifyRun(p, runId, level);
      if (!stillMatches()) return;
      core.verification.update((list) => [...list, item]);
      core.verifyResult.set(item);
      if (runId) {
        core.turns.update((list) =>
          list.map((t) => (t.runId === runId ? { ...t, verification: item } : t)),
        );
      }
    } catch (err) {
      if (stillMatches()) core.setNotice(t("error.verificationFailed") + String(err));
    } finally {
      if (requestId === verifyRequestSeq) core.verifyBusy.set(false);
    }
  };

  return { runVerify };
}
