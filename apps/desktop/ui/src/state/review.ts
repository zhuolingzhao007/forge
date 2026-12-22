import { signal } from "nsh";
import { api } from "../api";
import type { RunHunksResponse, RunHunkState } from "../types";
import type { StoreCore } from "./core";

/** Per-file hunk review state for finished chat runs (keyed by run id + path). */
export function runHunkKey(runId: string, path: string): string {
  return runId + ":" + path;
}

export function createReview(core: StoreCore) {
  const { turns, setNotice } = core;
  const hunkReviews = signal<Record<string, RunHunkState>>({});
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

  const resetReviews = () => {
    seqByKey.clear();
    hunkReviews.set({});
  };

  return { hunkReviews, loadRunHunks, hunkStateFor, revertRunHunk, resetReviews };
}

export type ReviewState = ReturnType<typeof createReview>;
