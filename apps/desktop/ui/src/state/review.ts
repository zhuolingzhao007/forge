import { signal } from "nsh";
import { api } from "../api";
import type {
  RollbackStepResponse,
  RunHunksResponse,
  RunHunkState,
  RunStep,
  RunStepsResponse,
} from "../types";
import type { StoreCore } from "./core";

/** Per-file hunk review state for finished chat runs (keyed by run id + path). */
export function runHunkKey(runId: string, path: string): string {
  return runId + ":" + path;
}

export function createReview(core: StoreCore) {
  const { turns, setNotice } = core;
  const hunkReviews = signal<Record<string, RunHunkState>>({});
  const runSteps = signal<Record<string, RunStep[]>>({});
  const runStepsBusy = signal<Record<string, boolean>>({});
  const seqByKey = new Map<string, number>();

  const setReview = (key: string, value: RunHunkState | null) => {
    hunkReviews.update((map) => {
      const next = { ...map };
      if (value === null) delete next[key];
      else next[key] = value;
      return next;
    });
  };

  const loadRunHunks = async (runId: string, path: string): Promise<void> => {
    const key = runHunkKey(runId, path);
    const seq = (seqByKey.get(key) || 0) + 1;
    seqByKey.set(key, seq);
    const prev = hunkReviews()[key];
    setReview(key, {
      loading: true,
      available: prev ? prev.available : false,
      hunks: prev ? prev.hunks : [],
      error: "",
    });
    try {
      const res = (await api("/run/hunks", { runId, path })) as RunHunksResponse;
      if (seqByKey.get(key) !== seq) return;
      setReview(key, { loading: false, available: true, hunks: res.hunks || [], error: "" });
    } catch (err) {
      if (seqByKey.get(key) !== seq) return;
      setReview(key, { loading: false, available: false, hunks: [], error: String(err) });
    }
  };

  const hunkStateFor = (runId: string, path: string): RunHunkState | undefined =>
    hunkReviews()[runHunkKey(runId, path)];

  const revertRunHunk = async (runId: string, path: string, hunkIndex: number): Promise<boolean> => {
    const key = runHunkKey(runId, path);
    const prev = hunkReviews()[key];
    setReview(key, {
      loading: true,
      available: prev ? prev.available : false,
      hunks: prev ? prev.hunks : [],
      error: "",
    });
    try {
      const res = await api("/run/revert-hunk", { runId, path, hunkIndex });
      if (res.clearsFile) {
        seqByKey.set(key, (seqByKey.get(key) || 0) + 1);
        setReview(key, null);
        turns.update((list) =>
          list.map((t) =>
            t.runId === runId
              ? {
                  ...t,
                  changes: t.changes.filter((c) => c.path !== path),
                  files: t.files.filter((f) => f.path !== path),
                }
              : t,
          ),
        );
        setNotice(`已拒绝 ${path} 的剩余差异（文件已恢复为本次运行前状态）`);
      } else {
        await loadRunHunks(runId, path);
        setNotice(`已拒绝 ${path} 的第 ${hunkIndex + 1} 个差异块`);
      }
      return true;
    } catch (err) {
      if (prev) setReview(key, { ...prev, loading: false });
      else setReview(key, null);
      setNotice("拒绝差异块失败: " + String(err));
      return false;
    }
  };

  const setStepsBusy = (runId: string, busy: boolean) => {
    runStepsBusy.update((map) => ({ ...map, [runId]: busy }));
  };

  const loadRunSteps = async (runId: string): Promise<void> => {
    setStepsBusy(runId, true);
    try {
      const res = (await api("/run/steps", { runId })) as RunStepsResponse;
      runSteps.update((map) => ({ ...map, [runId]: res.steps || [] }));
    } catch {
      runSteps.update((map) => ({ ...map, [runId]: map[runId] || [] }));
    } finally {
      setStepsBusy(runId, false);
    }
  };

  const rollbackRunStep = async (runId: string, step: number): Promise<boolean> => {
    setStepsBusy(runId, true);
    try {
      const res = (await api("/run/rollback-step", { runId, step })) as RollbackStepResponse;
      const cleared = res.clearedPaths || [];
      if (cleared.length > 0) {
        turns.update((list) =>
          list.map((t) =>
            t.runId === runId
              ? {
                  ...t,
                  changes: t.changes.filter((c) => !cleared.includes(c.path)),
                  files: t.files.filter((f) => !cleared.includes(f.path)),
                }
              : t,
          ),
        );
      }
      const paths = Object.keys(hunkReviews())
        .filter((key) => key.startsWith(runId + ":"))
        .map((key) => key.slice(runId.length + 1));
      for (const path of paths) {
        if (cleared.includes(path)) setReview(runHunkKey(runId, path), null);
        else void loadRunHunks(runId, path);
      }
      await loadRunSteps(runId);
      const clearedText = cleared.length > 0 ? `，清除 ${cleared.length} 个已还原文件的变更` : "";
      setNotice(`已回滚到步骤 ${step}（恢复 ${Number(res.restored || 0)} 个文件${clearedText}）`);
      return true;
    } catch (err) {
      setNotice("回滚步骤失败: " + String(err));
      return false;
    } finally {
      setStepsBusy(runId, false);
    }
  };

  const undoRun = async (runId: string, path?: string) => {
    try {
      const res = await api("/run/undo", path ? { runId, paths: [path] } : { runId });
      const restored = Number(res.restored || 0);
      const removed = Number(res.removed || 0);
      turns.update((list) =>
        list.map((t) =>
          t.runId === runId
            ? path
              ? {
                  ...t,
                  changes: t.changes.filter((c) => c.path !== path),
                  files: t.files.filter((f) => f.path !== path),
                }
              : { ...t, changes: [], files: [] }
            : t,
        ),
      );
      const detail = `恢复 ${restored} 个文件${removed > 0 ? `，删除 ${removed} 个新文件` : ""}`;
      resetReviews();
      setNotice(path ? `已撤销 ${path} 的修改（${detail}）` : `已撤销本轮修改（${detail}）`);
    } catch (err) {
      setNotice("撤销失败: " + String(err));
    }
  };

  const resetReviews = () => {
    seqByKey.clear();
    hunkReviews.set({});
    runSteps.set({});
    runStepsBusy.set({});
  };

  return {
    hunkReviews, runSteps, runStepsBusy,
    loadRunHunks, hunkStateFor, revertRunHunk,
    loadRunSteps, rollbackRunStep, undoRun, resetReviews,
  };
}

export type ReviewState = ReturnType<typeof createReview>;
