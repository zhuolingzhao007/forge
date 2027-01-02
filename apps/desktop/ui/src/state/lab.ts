import { signal } from "nsh";
import { t } from "../i18n";
import { api } from "../api";
import type { ProjectContext } from "./core";
import type { PublicState } from "./publicState";
import { listSnapshots } from "./fabric";
import { LOCAL_APPROVER } from "../lib/evolutionPlan";
import type { ActiveRevision, LabCandidate, RuntimeBundle } from "../types";

export function createLab(core: ProjectContext) {
  const labCandidates = signal<LabCandidate[]>([]);
  const labBundles = signal<RuntimeBundle[]>([]);
  const labActive = signal<ActiveRevision[]>([]);
  const labBusy = signal(false);

  const loadLab = async () => {
    try {
      const [candidates, releases] = await Promise.all([
        api("/lab/candidates", { limit: 100 }),
        api("/lab/releases", { limit: 100 }),
      ]);
      labCandidates.set(candidates.candidates || []);
      labBundles.set(releases.bundles || []);
      labActive.set(releases.active || []);
    } catch (err) {
      core.setNotice(t("error.loadLabFailed") + String(err));
    }
  };

  const createLabCandidate = async () => {
    if (labBusy()) return;
    labBusy.set(true);
    try {
      const projectId = core.project()?.id;
      const [latest] = await listSnapshots(projectId, 1);
      if (core.project()?.id !== projectId) return;
      if (!latest) {
        core.setNotice(t("graph.noSnapshotHint"));
        return;
      }
      const res = await api("/lab/candidate/create", { project_id: projectId, snapshot_id: latest.id });
      core.setNotice(t("project.fromSnapshotPrefix") + String(latest.id).slice(0, 8) + t("lab.candidateReadyHint"));
      if (res.candidate) await loadLab();
    } catch (err) {
      core.setNotice(t("error.createLabCandidateFailed") + String(err));
    } finally {
      labBusy.set(false);
    }
  };

  const buildLabCandidate = async (candidateId: string) => {
    if (labBusy()) return;
    labBusy.set(true);
    try {
      const { jobId } = await api("/lab/candidate/build", { candidate_id: candidateId });
      for (;;) {
        const job = await api("/evolution/job/status", { jobId });
        if (job.status === "completed") {
          core.setNotice(t("evolution.runtimeBundleReady"));
          break;
        }
        if (job.status !== "running") throw new Error(job.error || t("mission.taskInterrupted"));
        core.setNotice(job.stage);
        await new Promise<void>((resolve) => setTimeout(resolve, 1500));
      }
    } catch (err) {
      core.setNotice(t("error.buildFailed") + String(err).slice(-500));
    } finally {
      await loadLab();
      labBusy.set(false);
    }
  };

  const promoteBundle = async (bundleId: string) => {
    if (labBusy()) return;
    labBusy.set(true);
    try {
      await api("/lab/promote", { bundle_id: bundleId, approved_by: LOCAL_APPROVER });
      core.setNotice(t("status.releaseApproved") + bundleId.slice(0, 8));
      await loadLab();
    } catch (err) {
      core.setNotice(t("error.releaseFailed") + String(err));
    } finally {
      labBusy.set(false);
    }
  };

  const rollbackBundle = async (target: string) => {
    if (labBusy()) return;
    labBusy.set(true);
    try {
      await api("/lab/rollback", { target, approved_by: LOCAL_APPROVER });
      core.setNotice(t("status.releaseRolledBack") + target);
      await loadLab();
    } catch (err) {
      core.setNotice(t("error.rollbackReleaseFailed") + String(err));
    } finally {
      labBusy.set(false);
    }
  };

  return { labCandidates, labBundles, labActive, labBusy, loadLab, createLabCandidate, buildLabCandidate, promoteBundle, rollbackBundle };
}

export type LabState = PublicState<ReturnType<typeof createLab>>;
