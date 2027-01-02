export type GitFileStatus = {
  path: string;
  oldPath: string | null;
  index: string;
  worktree: string;
  status: string;
  staged: boolean;
  unstaged: boolean;
  untracked: boolean;
};

export type GitStatus = {
  branch: string;
  upstream: string;
  ahead: number;
  behind: number;
  files: GitFileStatus[];
  truncated: boolean;
};

export type GitDiff = {
  path: string;
  staged: string;
  unstaged: string;
  untracked: boolean;
  truncated: boolean;
};

export type GitBranch = {
  name: string;
  upstream: string;
  shortSha: string;
  subject: string;
  time: number;
  isCurrent: boolean;
};

export type GitBranches = {
  current: string;
  branches: GitBranch[];
};

export type GitCommit = {
  sha: string;
  shortSha: string;
  author: string;
  time: number;
  subject: string;
  refs: string;
};

export type GitLog = {
  commits: GitCommit[];
};

export type GitCommitFile = {
  path: string;
  additions: number | null;
  deletions: number | null;
};

export type GitCommitDetail = {
  sha: string;
  shortSha: string;
  author: string;
  email: string;
  time: number;
  subject: string;
  body: string;
  files: GitCommitFile[];
  diff: string;
  truncated: boolean;
};

export type GitSyncOp = "fetch" | "pull" | "push";

export type GitSyncResult = {
  ok: boolean;
  op: string;
  output: string;
};

export type GitReviewSeverity = "high" | "medium" | "low";

export type GitReviewIssue = {
  severity: GitReviewSeverity;
  path: string;
  line: number | null;
  title: string;
  detail: string;
};

export type GitAiReview = {
  summary: string;
  issues: GitReviewIssue[];
  truncated: boolean;
};
