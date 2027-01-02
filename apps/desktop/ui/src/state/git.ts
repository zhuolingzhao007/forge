import { signal } from "nsh";
import { t, msgKey, type MessageKey } from "../i18n";
import { api } from "../api";
import type { StoreCore } from "./core";
import type { PublicState } from "./publicState";
import type {
  GitAiReview,
  GitBranches,
  GitCommitDetail,
  GitDiff,
  GitLog,
  GitStatus,
  GitSyncOp,
} from "../types";

export type GitTab = "changes" | "branches" | "history";

const SYNC_LABELS: Record<GitSyncOp, MessageKey> = { fetch: msgKey("action.fetch"), pull: msgKey("action.pull"), push: msgKey("action.push") };

/** Git panel state: working tree, diffs, branches, commit history and remote sync. */
export function createGit(core: Pick<StoreCore, "project" | "setNotice">) {
  const gitStatus = signal<GitStatus | null>(null);
  const gitBusy = signal(false);
  const gitError = signal("");
  const gitSelectedPath = signal<string | null>(null);
  const gitDiff = signal<GitDiff | null>(null);
  const gitDiffBusy = signal(false);
  const gitCommitMessage = signal("");
  const gitCommitBusy = signal(false);
  const gitTab = signal<GitTab>("changes");
  const gitBranches = signal<GitBranches | null>(null);
  const gitBranchesBusy = signal(false);
  const gitLog = signal<GitLog | null>(null);
  const gitLogBusy = signal(false);
  const gitSelectedCommit = signal<string | null>(null);
  const gitCommitDetail = signal<GitCommitDetail | null>(null);
  const gitCommitDetailBusy = signal(false);
  const gitSelectedBranch = signal<string | null>(null);
  const gitNewBranch = signal("");
  const gitBranchBusy = signal(false);
  const gitDiscardConfirm = signal<string | null>(null);
  const gitDiscardBusy = signal(false);
  const gitSyncBusy = signal<GitSyncOp | "">("");
  const gitAiBusy = signal<"" | "message" | "review" | "explain">("");
  const gitAiReview = signal<GitAiReview | null>(null);
  const gitAiReviewScope = signal<"all" | "staged">("all");
  const gitAiExplanation = signal<string | null>(null);
  const gitAiExplainKind = signal<"" | "file" | "commit">("");
  let statusSeq = 0;
  let diffSeq = 0;
  let branchesSeq = 0;
  let logSeq = 0;
  let detailSeq = 0;

  const resetGit = () => {
    statusSeq += 1;
    diffSeq += 1;
    branchesSeq += 1;
    logSeq += 1;
    detailSeq += 1;
    gitStatus.set(null);
    gitError.set("");
    gitSelectedPath.set(null);
    gitDiff.set(null);
    gitDiffBusy.set(false);
    gitBusy.set(false);
    gitCommitMessage.set("");
    gitCommitBusy.set(false);
    gitTab.set("changes");
    gitBranches.set(null);
    gitBranchesBusy.set(false);
    gitLog.set(null);
    gitLogBusy.set(false);
    gitSelectedCommit.set(null);
    gitCommitDetail.set(null);
    gitCommitDetailBusy.set(false);
    gitSelectedBranch.set(null);
    gitNewBranch.set("");
    gitBranchBusy.set(false);
    gitDiscardConfirm.set(null);
    gitDiscardBusy.set(false);
    gitSyncBusy.set("");
    gitAiBusy.set("");
    gitAiReview.set(null);
    gitAiReviewScope.set("all");
    gitAiExplanation.set(null);
    gitAiExplainKind.set("");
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
      gitDiff.set(res);
    } catch (err) {
      if (seq !== diffSeq) return;
      gitDiff.set(null);
      core.setNotice(t("error.diffLoadFailed") + String(err));
    } finally {
      if (seq === diffSeq) gitDiffBusy.set(false);
    }
  };

  const loadGitBranches = async (): Promise<void> => {
    const p = core.project();
    const seq = ++branchesSeq;
    if (!p) {
      gitBranches.set(null);
      gitBranchesBusy.set(false);
      return;
    }
    gitBranchesBusy.set(true);
    try {
      const data = await api("/git/branches", { workspace: p.root });
      if (seq !== branchesSeq || core.project()?.id !== p.id) return;
      const list = data.branches || [];
      gitBranches.set({ current: data.current || "", branches: list });
      const selected = gitSelectedBranch();
      if (!selected || !list.some((b) => b.name === selected)) {
        gitSelectedBranch.set(data.current || (list.length > 0 ? list[0].name : null));
      }
    } catch (err) {
      if (seq !== branchesSeq) return;
      gitBranches.set(null);
      core.setNotice(t("error.loadBranchesFailed") + String(err));
    } finally {
      if (seq === branchesSeq) gitBranchesBusy.set(false);
    }
  };

  const loadGitLog = async (): Promise<void> => {
    const p = core.project();
    const seq = ++logSeq;
    if (!p) {
      gitLog.set(null);
      gitLogBusy.set(false);
      return;
    }
    gitLogBusy.set(true);
    try {
      const res = await api("/git/log", { workspace: p.root, limit: 40 });
      if (seq !== logSeq || core.project()?.id !== p.id) return;
      gitLog.set(res);
    } catch (err) {
      if (seq !== logSeq) return;
      gitLog.set(null);
      core.setNotice(t("error.loadCommitHistoryFailed") + String(err));
    } finally {
      if (seq === logSeq) gitLogBusy.set(false);
    }
  };

  const loadGitTabData = async (): Promise<void> => {
    const tab = gitTab();
    if (tab === "branches") await loadGitBranches();
    else if (tab === "history") await loadGitLog();
  };

  const openGitTab = async (tab: GitTab): Promise<void> => {
    gitTab.set(tab);
    if (tab === "branches") await loadGitBranches();
    else if (tab === "history") await loadGitLog();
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
      const status = await api("/git/status", { workspace: p.root });
      if (seq !== statusSeq || core.project()?.id !== p.id) return;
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
      await loadGitTabData();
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
    gitDiscardConfirm.set(null);
    gitAiExplanation.set(null);
    gitAiExplainKind.set("");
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
      core.setNotice((stage ? t("git.stageFailed") : t("error.unstageFailed")) + String(err));
    } finally {
      gitBusy.set(false);
    }
  };

  const stageAllGit = async (stage: boolean): Promise<void> => {
    const p = core.project();
    if (!p || gitBusy()) return;
    const files = gitStatus()?.files || [];
    const paths = files.filter((f) => (stage ? f.unstaged : f.staged)).map((f) => f.path);
    if (paths.length === 0) return;
    gitBusy.set(true);
    try {
      await api("/git/stage", { workspace: p.root, paths, stage });
      await loadGitStatus();
    } catch (err) {
      core.setNotice((stage ? t("git.stageFailed") : t("error.unstageFailed")) + String(err));
    } finally {
      gitBusy.set(false);
    }
  };

  const commitGit = async (): Promise<void> => {
    const p = core.project();
    const message = gitCommitMessage().trim();
    if (!p || gitCommitBusy()) return;
    if (!message) {
      core.setNotice(t("git.commitMessageRequired"));
      return;
    }
    gitCommitBusy.set(true);
    try {
      const res = await api("/git/commit", { workspace: p.root, message });
      const first = String(res.output || "")
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean)[0];
      core.setNotice(first ? t("git.committedPrefix") + first : t("status.committed"));
      gitCommitMessage.set("");
      gitAiReview.set(null);
      await loadGitStatus();
    } catch (err) {
      core.setNotice(t("error.commitFailed") + String(err));
    } finally {
      gitCommitBusy.set(false);
    }
  };

  const selectGitCommit = async (sha: string | null): Promise<void> => {
    gitSelectedCommit.set(sha);
    gitAiExplanation.set(null);
    gitAiExplainKind.set("");
    const seq = ++detailSeq;
    const p = core.project();
    if (!p || !sha) {
      gitCommitDetail.set(null);
      gitCommitDetailBusy.set(false);
      return;
    }
    gitCommitDetailBusy.set(true);
    try {
      const res = await api("/git/show", { workspace: p.root, sha });
      if (seq !== detailSeq || gitSelectedCommit() !== sha) return;
      gitCommitDetail.set(res);
    } catch (err) {
      if (seq !== detailSeq) return;
      gitCommitDetail.set(null);
      core.setNotice(t("error.loadCommitFailed") + String(err));
    } finally {
      if (seq === detailSeq) gitCommitDetailBusy.set(false);
    }
  };

  const switchGitBranch = async (name: string): Promise<void> => {
    const p = core.project();
    if (!p || gitBranchBusy() || !name) return;
    gitBranchBusy.set(true);
    try {
      await api("/git/branch/switch", { workspace: p.root, name });
      core.setNotice(t("git.switchedToBranch") + name);
      gitSelectedBranch.set(name);
      gitSelectedPath.set(null);
      gitDiff.set(null);
      await loadGitStatus();
    } catch (err) {
      core.setNotice(t("error.switchBranchFailed") + String(err));
    } finally {
      gitBranchBusy.set(false);
    }
  };

  const createGitBranch = async (): Promise<void> => {
    const p = core.project();
    const name = gitNewBranch().trim();
    if (!p || gitBranchBusy()) return;
    if (!name) {
      core.setNotice(t("git.enterBranchNamePrompt"));
      return;
    }
    gitBranchBusy.set(true);
    try {
      await api("/git/branch/create", { workspace: p.root, name });
      core.setNotice(t("git.branchCreated") + name);
      gitNewBranch.set("");
      gitSelectedBranch.set(name);
      gitSelectedPath.set(null);
      gitDiff.set(null);
      await loadGitStatus();
    } catch (err) {
      core.setNotice(t("error.createBranchFailed") + String(err));
    } finally {
      gitBranchBusy.set(false);
    }
  };

  const requestDiscardGit = (path: string): void => {
    gitDiscardConfirm.set(path);
  };

  const cancelDiscardGit = (): void => {
    gitDiscardConfirm.set(null);
  };

  const discardGitPath = async (path: string): Promise<void> => {
    const p = core.project();
    if (!p || gitDiscardBusy()) return;
    gitDiscardBusy.set(true);
    try {
      const res = await api("/git/discard", { workspace: p.root, path });
      core.setNotice(res && res.untracked ? t("git.deletedUntrackedPrefix") + path : t("git.restoredPrefix") + path);
      gitDiscardConfirm.set(null);
      if (gitSelectedPath() === path) {
        gitSelectedPath.set(null);
        gitDiff.set(null);
      }
      await loadGitStatus();
    } catch (err) {
      core.setNotice(t("error.restoreFailed") + String(err));
    } finally {
      gitDiscardBusy.set(false);
    }
  };

  const syncGit = async (op: GitSyncOp): Promise<void> => {
    const p = core.project();
    if (!p || gitSyncBusy() !== "") return;
    gitSyncBusy.set(op);
    try {
      const res = await api("/git/sync", { workspace: p.root, op });
      const first = String((res && res.output) || "")
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean)[0];
      core.setNotice(t(SYNC_LABELS[op]) + t("common.done") + (first ? "：" + first : ""));
      await loadGitStatus();
    } catch (err) {
      core.setNotice(t(SYNC_LABELS[op]) + t("error.failedPrefixTitle") + String(err));
    } finally {
      gitSyncBusy.set("");
    }
  };

  const generateGitCommitMessage = async (): Promise<void> => {
    const p = core.project();
    if (!p || gitAiBusy() !== "") return;
    gitAiBusy.set("message");
    try {
      const res = await api("/git/ai/commit-message", { workspace: p.root });
      const message = String((res && res.message) || "").trim();
      if (!message) {
        core.setNotice(t("error.commitMessageEmpty"));
        return;
      }
      gitCommitMessage.set(message);
      core.setNotice(t("git.commitMessageGenerated"));
    } catch (err) {
      core.setNotice(t("error.generateCommitMessageFailed") + String(err));
    } finally {
      gitAiBusy.set("");
    }
  };

  const reviewGitDiff = async (): Promise<void> => {
    const p = core.project();
    if (!p || gitAiBusy() !== "") return;
    gitAiBusy.set("review");
    try {
      const res = await api("/git/ai/review", {
        workspace: p.root,
        scope: gitAiReviewScope(),
      });
      gitAiReview.set({
        summary: String((res && res.summary) || ""),
        issues: (res && res.issues) || [],
        truncated: !!(res && res.truncated),
      });
    } catch (err) {
      core.setNotice(t("error.aiReviewFailed") + String(err));
    } finally {
      gitAiBusy.set("");
    }
  };

  const setGitReviewScope = (scope: "all" | "staged"): void => {
    if (gitAiReviewScope() === scope) return;
    gitAiReviewScope.set(scope);
    gitAiReview.set(null);
  };

  const clearGitAiReview = (): void => {
    gitAiReview.set(null);
  };

  const explainGitFile = async (path: string): Promise<void> => {
    const p = core.project();
    if (!p || gitAiBusy() !== "" || !path) return;
    gitAiBusy.set("explain");
    gitAiExplainKind.set("file");
    gitAiExplanation.set(null);
    try {
      const res = await api("/git/ai/explain", { workspace: p.root, path });
      const explanation = String((res && res.explanation) || "").trim();
      if (!explanation) {
        gitAiExplainKind.set("");
        core.setNotice(t("error.aiExplanationEmpty"));
        return;
      }
      gitAiExplanation.set(explanation);
    } catch (err) {
      gitAiExplainKind.set("");
      core.setNotice(t("error.aiExplainFailed") + String(err));
    } finally {
      gitAiBusy.set("");
    }
  };

  const explainGitCommit = async (sha: string): Promise<void> => {
    const p = core.project();
    if (!p || gitAiBusy() !== "" || !sha) return;
    gitAiBusy.set("explain");
    gitAiExplainKind.set("commit");
    gitAiExplanation.set(null);
    try {
      const res = await api("/git/ai/explain", { workspace: p.root, sha });
      const explanation = String((res && res.explanation) || "").trim();
      if (!explanation) {
        gitAiExplainKind.set("");
        core.setNotice(t("error.aiExplanationEmpty"));
        return;
      }
      gitAiExplanation.set(explanation);
    } catch (err) {
      gitAiExplainKind.set("");
      core.setNotice(t("error.aiExplainFailed") + String(err));
    } finally {
      gitAiBusy.set("");
    }
  };

  const clearGitAiExplanation = (): void => {
    gitAiExplanation.set(null);
    gitAiExplainKind.set("");
  };

  const setGitNewBranch = (value: string): void => {
    gitNewBranch.set(value);
  };

  const setGitSelectedBranch = (name: string): void => {
    gitSelectedBranch.set(name);
  };

  const setGitCommitMessage = (value: string): void => {
    gitCommitMessage.set(value);
  };

  return {
    gitStatus, gitBusy, gitError, gitSelectedPath, gitDiff, gitDiffBusy,
    gitCommitMessage, gitCommitBusy,
    gitTab, gitBranches, gitBranchesBusy, gitLog, gitLogBusy,
    gitSelectedCommit, gitCommitDetail, gitCommitDetailBusy,
    gitSelectedBranch, gitNewBranch, gitBranchBusy,
    gitDiscardConfirm, gitDiscardBusy, gitSyncBusy,
    gitAiBusy, gitAiReview, gitAiReviewScope, gitAiExplanation, gitAiExplainKind,
    resetGit, loadGitStatus, loadGitBranches, loadGitLog, openGitTab,
    selectGitFile, stageGitPath, stageAllGit, commitGit,
    selectGitCommit, switchGitBranch, createGitBranch,
    requestDiscardGit, cancelDiscardGit, discardGitPath, syncGit,
    generateGitCommitMessage, reviewGitDiff, setGitReviewScope, clearGitAiReview,
    explainGitFile, explainGitCommit, clearGitAiExplanation,
    setGitNewBranch, setGitSelectedBranch, setGitCommitMessage,
  };
}

export type GitState = PublicState<ReturnType<typeof createGit>>;
