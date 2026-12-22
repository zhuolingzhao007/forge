import { signal } from "nsh";
import { api } from "../api";
import type { StoreCore } from "./core";
import type { GitDiff, GitStatus } from "../types";

/** Git panel state: working tree status, selected file diff, stage/unstage and commit. */
export function createGit(core: StoreCore) {
  const gitStatus = signal<GitStatus | null>(null);
  const gitBusy = signal(false);
  const gitError = signal("");
  const gitSelectedPath = signal<string | null>(null);
  const gitDiff = signal<GitDiff | null>(null);
  const gitDiffBusy = signal(false);
  const gitCommitMessage = signal("");
  const gitCommitBusy = signal(false);
  let statusSeq = 0;
  let diffSeq = 0;

  const resetGit = () => {
    statusSeq += 1;
    diffSeq += 1;
    gitStatus.set(null);
    gitError.set("");
    gitSelectedPath.set(null);
    gitDiff.set(null);
    gitDiffBusy.set(false);
    gitBusy.set(false);
    gitCommitMessage.set("");
    gitCommitBusy.set(false);
  };

  const loadGitDiff = async (path: string | null): Promise<void> => {
    const p = core.project();
    const seq = ++diffSeq;
    if (!p || !path) {
      gitDiff.set(null);
      gitDiffBusy.set(false);
      return;
    }
    gitDiffBusy.set(true);
    try {
      const res = await api("/git/diff", { workspace: p.root, path });
      if (seq !== diffSeq || gitSelectedPath() !== path) return;
      gitDiff.set(res as GitDiff);
    } catch (err) {
      if (seq !== diffSeq) return;
      gitDiff.set(null);
      core.setNotice("读取差异失败: " + String(err));
    } finally {
      if (seq === diffSeq) gitDiffBusy.set(false);
    }
  };

  const loadGitStatus = async (): Promise<void> => {
    const p = core.project();
    const seq = ++statusSeq;
    if (!p) {
      resetGit();
      return;
    }
    gitBusy.set(true);
    gitError.set("");
    try {
      const res = await api("/git/status", { workspace: p.root });
      if (seq !== statusSeq || core.project()?.id !== p.id) return;
      const status = res as GitStatus;
      gitStatus.set(status);
      const selected = gitSelectedPath();
      if (selected) {
        if ((status.files || []).some((f) => f.path === selected)) {
          await loadGitDiff(selected);
        } else {
          gitSelectedPath.set(null);
          gitDiff.set(null);
        }
      }
    } catch (err) {
      if (seq !== statusSeq) return;
      gitStatus.set(null);
      gitError.set(String(err));
      gitSelectedPath.set(null);
      gitDiff.set(null);
    } finally {
      if (seq === statusSeq) gitBusy.set(false);
    }
  };

  const selectGitFile = async (path: string | null): Promise<void> => {
    gitSelectedPath.set(path);
    if (path) {
      await loadGitDiff(path);
    } else {
      diffSeq += 1;
      gitDiff.set(null);
      gitDiffBusy.set(false);
    }
  };

  const stageGitPath = async (path: string, stage: boolean): Promise<void> => {
    const p = core.project();
    if (!p || gitBusy()) return;
    gitBusy.set(true);
    try {
      await api("/git/stage", { workspace: p.root, path, stage });
      await loadGitStatus();
    } catch (err) {
      core.setNotice((stage ? "暂存失败: " : "取消暂存失败: ") + String(err));
    } finally {
      gitBusy.set(false);
    }
  };

  const commitGit = async (): Promise<void> => {
    const p = core.project();
    const message = gitCommitMessage().trim();
    if (!p || gitCommitBusy()) return;
    if (!message) {
      core.setNotice("请填写提交信息");
      return;
    }
    gitCommitBusy.set(true);
    try {
      const res = await api("/git/commit", { workspace: p.root, message });
      const first = String(res.output || "")
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean)[0];
      core.setNotice(first ? "已提交：" + first : "已提交");
      gitCommitMessage.set("");
      await loadGitStatus();
    } catch (err) {
      core.setNotice("提交失败: " + String(err));
    } finally {
      gitCommitBusy.set(false);
    }
  };

  return {
    gitStatus, gitBusy, gitError, gitSelectedPath, gitDiff, gitDiffBusy,
    gitCommitMessage, gitCommitBusy,
    resetGit, loadGitStatus, selectGitFile, stageGitPath, commitGit,
  };
}

export type GitState = ReturnType<typeof createGit>;
