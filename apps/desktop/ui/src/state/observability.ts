import { signal } from "nsh";
import { t } from "../i18n";
import { api } from "../api";
import type { ObservabilityResponse } from "../types";
import type { StoreCore } from "./core";

/** Cost/observability panel state: aggregate runs, waste metrics and per-request spans. */
export function createObservability(core: Pick<StoreCore, "setNotice">) {
  const observability = signal<ObservabilityResponse | null>(null);
  const observabilityBusy = signal(false);
  let seq = 0;
  let requestedRunId: string | undefined;

  const loadObservability = async (runId?: string): Promise<void> => {
    const my = ++seq;
    requestedRunId = runId;
    observabilityBusy.set(true);
    try {
      const res = await api("/observability", runId ? { run_id: runId } : {});
      if (my !== seq) return;
      observability.set(res);
    } catch (err) {
      if (my !== seq) return;
      core.setNotice(t("error.costLoadFailed") + String(err));
    } finally {
      if (my === seq) observabilityBusy.set(false);
    }
  };

  const refreshObservability = () => loadObservability(requestedRunId);

  return { observability, observabilityBusy, loadObservability, refreshObservability };
}

export type ObservabilityState = ReturnType<typeof createObservability>;
