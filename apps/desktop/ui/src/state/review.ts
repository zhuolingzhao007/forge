import { signal } from "nsh";
import { t } from "../i18n";
import { api } from "../api";
import type { RunHunkState, RunStep } from "../types";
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
      const res = await api("/run/hunks", { runId, path });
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
        setNotice(t("git.rejectedRemaining", { path }));
      } else {
        await loadRunHunks(runId, path);
        setNotice(t("git.hunkRejected", { path, n: hunkIndex + 1 }));
      }
      return true;
    } catch (err) {
      if (prev) setReview(key, { ...prev, loading: false });
      else setReview(key, null);
      setNotice(t("error.rejectHunkFailed") + String(err));
      return false;
    }
  };

  const setStepsBusy = (runId: string, busy: boolean) => {
    runStepsBusy.update((map) => ({ ...map, [runId]: busy }));
  };

  const loadRunSteps = async (runId: string): Promise<void> => {
    setStepsBusy(runId, true);
    try {
      const res = await api("/run/steps", { runId });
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
      const res = await api("/run/rollback-step", { runId, step });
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
      const clearedText = cleared.length > 0 ? t("git.clearedRestoredChanges", { n: cleared.length }) : "";
      setNotice(t("git.rolledBackToStep", { step, count: Number(res.restored || 0), cleared: clearedText }));
      return true;
    } catch (err) {
      setNotice(t("error.rollbackStepFailed") + String(err));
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
      const detail = t("git.restoredFiles", { count: restored }) + (removed > 0 ? t("mission.removedNewFilesCount", { n: removed }) : "");
      resetReviews();
      setNotice(path ? t("git.revertedChangesNotice", { path, detail }) : t("git.revertedTurnChanges", { detail }));
    } catch (err) {
      setNotice(t("error.revertFailed") + String(err));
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
