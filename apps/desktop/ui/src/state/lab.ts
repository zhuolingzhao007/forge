import { signal } from "nsh";
import { api } from "../api";
import type { ProjectContext } from "./core";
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
      core.setNotice("读取实验室失败: " + String(err));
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
        core.setNotice("还没有快照：先运行一次任务，再回实验室建候选");
        return;
      }
      const res = await api("/lab/candidate/create", { project_id: projectId, snapshot_id: latest.id });
      core.setNotice("已从快照 " + String(latest.id).slice(0, 8) + " 创建候选，下一步在终端构建它");
      if (res.candidate) await loadLab();
    } catch (err) {
      core.setNotice("创建实验室候选失败: " + String(err));
    } finally {
      labBusy.set(false);
    }
  };

  const promoteBundle = async (bundleId: string) => {
    if (labBusy()) return;
    labBusy.set(true);
    try {
      await api("/lab/promote", { bundle_id: bundleId, approved_by: LOCAL_APPROVER });
      core.setNotice("已批准发布 " + bundleId.slice(0, 8));
      await loadLab();
    } catch (err) {
      core.setNotice("发布失败: " + String(err));
    } finally {
      labBusy.set(false);
    }
  };

  const rollbackBundle = async (target: string) => {
    if (labBusy()) return;
    labBusy.set(true);
    try {
      await api("/lab/rollback", { target, approved_by: LOCAL_APPROVER });
      core.setNotice("已回滚发布 " + target);
      await loadLab();
    } catch (err) {
      core.setNotice("回滚发布失败: " + String(err));
    } finally {
      labBusy.set(false);
    }
  };

  return { labCandidates, labBundles, labActive, labBusy, loadLab, createLabCandidate, promoteBundle, rollbackBundle };
}

export type LabState = ReturnType<typeof createLab>;
