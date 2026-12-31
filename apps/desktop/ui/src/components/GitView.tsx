import { EntryView, SwitchView } from "../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../ui/motion";
import { Scroll, Text, View } from "nsh";
import { NativeInput } from "../ui/input";
import { Icon } from "ui-native";
import type { StoreCore } from "../state/core";
import type { GitState } from "../state/git";
import type { GitBranch, GitFileStatus } from "../types";
import { diffLineClass, diffStats, parseDiffLines } from "../lib/diff";
import { relativeTime } from "../ui/format";
import { NoticeBar, PageHeader, PageView } from "../ui/page";
import { Btn, Chip, IconBtn } from "../ui/primitives";
import { t } from "../i18n";

function DiffLines(props: { text: () => string }) {
  return (
    <Each of={parseDiffLines(props.text())} key="index">
      {(line) => (
        <Text
          class={"font-mono text-[11px] " + diffLineClass(line().kind)}
          style={{ lineHeight: 17 }}
        >
          {line().text}
        </Text>
      )}
    </Each>
  );
}

function fileBadge(file: GitFileStatus): string {
  if (file.untracked) return "??";
  if (file.staged && !file.unstaged) return file.index.trim() || file.status.trim();
  if (file.staged && file.unstaged) return file.status.trim();
  return file.worktree.trim() || file.status.trim();
}

function fileTone(file: GitFileStatus): "success" | "accent" | "warning" | "danger" {
  const label = fileBadge(file);
  if (label.includes("D")) return "danger";
  if (file.untracked) return "success";
  if (file.staged && !file.unstaged) return "accent";
  return "warning";
}

function commitTime(seconds: number): string {
  return seconds > 0 ? relativeTime(seconds * 1000) : "-";
}

function severityLabel(sev: string): string {
  if (sev === "high") return t("common.high");
  if (sev === "low") return t("common.low");
  return t("common.medium");
}

function severityTone(sev: string): "danger" | "warning" | "accent" {
  if (sev === "high") return "danger";
  if (sev === "low") return "accent";
  return "warning";
}

/** Project Git panel: changes, branches, commit history, diffs, stage/discard and remote sync. */
export function GitView(props: { state: GitState & Pick<StoreCore, "project" | "notice" | "toggleRightPanel"> }) {
  const s = props.state;
  const files = () => (s.gitStatus() ? s.gitStatus()!.files : []);
  const stagedCount = () => files().filter((f) => f.staged).length;
  const unstagedCount = () => files().filter((f) => f.unstaged).length;
  const selectedFile = () => files().find((f) => f.path === s.gitSelectedPath()) || null;
  const branches = () => (s.gitBranches() ? s.gitBranches()!.branches : []);
  const selectedBranch = (): GitBranch | null =>
    branches().find((b) => b.name === s.gitSelectedBranch()) || null;
  const commits = () => (s.gitLog() ? s.gitLog()!.commits : []);
  const stagedStats = () => diffStats(s.gitDiff()?.staged || "");
  const unstagedStats = () => diffStats(s.gitDiff()?.unstaged || "");
  const sub = () => {
    const st = s.gitStatus();
    if (!st) return "status · diff · stage · commit";
    const track = st.upstream ? ` → ${st.upstream}` : "";
    return t("git.stagedSummary", { branch: st.branch, track, staged: stagedCount(), total: files().length });
  };

  return (
    <PageView>
      <PageHeader title="Git" sub={sub()}>
        <View class="flex-1" />
        <Btn
          variant="pill"
          disabled={s.gitBusy() || s.project() === null}
          onPress={() => void s.loadGitStatus()}
          testID="git-refresh"
        >
          <Icon name="refresh-cw" size={12} />
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>{t("action.refresh")}</Text>
        </Btn>
        <IconBtn
          name="panel-right"
          label={t("git.toggleCommitPanel")}
          size={15}
          onPress={() => s.toggleRightPanel("git")}
          testID="toggle-right-panel-git"
        />
      </PageHeader>
      <NoticeBar message={() => s.notice()} />

      <If when={s.project() === null}>
        <EntryView preset={CARD_IN} class="flex-col items-center gap-2 pt-10 px-4">
          <View class="text-faint">
            <Icon name="git-branch" size={28} />
          </View>
          <Text class="text-[13px] text-muted-foreground">{t("git.selectProjectHint")}</Text>
        </EntryView>
      </If>

      <If when={s.project() !== null && s.gitError() !== ""}>
        <EntryView preset={CARD_IN} class="flex-col items-center gap-2 pt-10 px-4">
          <View class="text-faint">
            <Icon name="circle-alert" size={28} />
          </View>
          <Text class="text-[13px] text-foreground" style={{ fontWeight: 550 }}>{t("git.statusReadError")}</Text>
          <Text class="text-[12px] text-muted-foreground">{s.gitError()}</Text>
          <Btn variant="pill" onPress={() => void s.loadGitStatus()} testID="git-retry">
            <Text class="text-[12px] text-foreground">{t("action.retry")}</Text>
          </Btn>
        </EntryView>
      </If>

      <If when={s.project() !== null && s.gitError() === ""}>
        <View class="flex-1 flex-row" style={{ minHeight: 0 }}>
          <View class="flex-col border-r border-border bg-surface" style={{ width: 300, flexShrink: 0, minHeight: 0 }}>
            <View class="flex-col gap-1.5 border-b border-border px-3 py-2.5">
              <View class="flex-row items-center gap-1.5">
                <View class="text-accent">
                  <Icon name="git-branch" size={14} />
                </View>
                <Text class="font-mono text-[12px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                  {s.gitStatus()?.branch || (s.gitBusy() ? t("status.checkingLoading") : "-")}
                </Text>
                <If when={(s.gitStatus()?.ahead || 0) > 0}>
                  <Chip label={`↑${s.gitStatus()!.ahead}`} tone="accent" />
                </If>
                <If when={(s.gitStatus()?.behind || 0) > 0}>
                  <Chip label={`↓${s.gitStatus()!.behind}`} tone="warning" />
                </If>
              </View>
              <Text class="text-[11px] text-faint truncate">
                {s.gitStatus()?.upstream ? t("common.tracking", { u: s.gitStatus()!.upstream }) : t("git.noUpstream")}
                {s.gitStatus()?.truncated ? t("git.filesTruncatedHint") : ""}
              </Text>
              <View class="flex-row items-center gap-1">
                <Btn
                  variant="pill"
                  disabled={s.gitSyncBusy() !== "" || s.gitBusy()}
                  onPress={() => void s.syncGit("fetch")}
                  testID="git-sync-fetch"
                >
                  <Icon name="refresh-cw" size={11} />
                  <Text class="text-[11px] text-foreground">{s.gitSyncBusy() === "fetch" ? t("status.fetching") : t("action.fetch")}</Text>
                </Btn>
                <Btn
                  variant="pill"
                  disabled={s.gitSyncBusy() !== "" || s.gitBusy()}
                  onPress={() => void s.syncGit("pull")}
                  testID="git-sync-pull"
                >
                  <Icon name="download" size={11} />
                  <Text class="text-[11px] text-foreground">{s.gitSyncBusy() === "pull" ? t("status.pulling") : t("action.pull")}</Text>
                </Btn>
                <Btn
                  variant="pill"
                  disabled={s.gitSyncBusy() !== "" || s.gitBusy()}
                  onPress={() => void s.syncGit("push")}
                  testID="git-sync-push"
                >
                  <Icon name="upload" size={11} />
                  <Text class="text-[11px] text-foreground">{s.gitSyncBusy() === "push" ? t("status.pushing") : t("action.push")}</Text>
                </Btn>
              </View>
            </View>

            <View class="flex-row items-center gap-1 border-b border-border px-2 py-1.5">
              <Btn
                variant="pill"
                active={s.gitTab() === "changes"}
                onPress={() => void s.openGitTab("changes")}
                testID="git-tab-changes"
              >
                <Text class="text-[11.5px] text-foreground">{t("git.changesLabelCount", { n: files().length })}</Text>
              </Btn>
              <Btn
                variant="pill"
                active={s.gitTab() === "branches"}
                onPress={() => void s.openGitTab("branches")}
                testID="git-tab-branches"
              >
                <Text class="text-[11.5px] text-foreground">{t("git.branches")}</Text>
              </Btn>
              <Btn
                variant="pill"
                active={s.gitTab() === "history"}
                onPress={() => void s.openGitTab("history")}
                testID="git-tab-history"
              >
                <Text class="text-[11.5px] text-foreground">{t("common.history")}</Text>
              </Btn>
            </View>

            <If when={s.gitTab() === "changes"}>
              <View class="flex-row items-center gap-1 border-b border-border px-2 py-1.5">
                <Btn
                  variant="pill"
                  disabled={s.gitBusy() || unstagedCount() === 0}
                  onPress={() => void s.stageAllGit(true)}
                  testID="git-stage-all"
                >
                  <Text class="text-[11px] text-foreground">{t("action.stageAll")}</Text>
                </Btn>
                <Btn
                  variant="pill"
                  disabled={s.gitBusy() || stagedCount() === 0}
                  onPress={() => void s.stageAllGit(false)}
                  testID="git-unstage-all"
                >
                  <Text class="text-[11px] text-foreground">{t("git.unstageAll")}</Text>
                </Btn>
              </View>
              <Scroll class="flex-1" style={{ minHeight: 0 }}>
                <View class="flex-col gap-[2px] p-1.5">
                  <If when={!s.gitBusy() && files().length === 0}>
                    <Text class="text-[12px] text-muted-foreground p-3" style={{ lineHeight: 18 }}>
                      {s.gitStatus() ? t("git.workingTreeClean") : t("git.loadingStatus")}
                    </Text>
                  </If>
                  <Each of={files()} key={(f) => f.path}>
                    {(file, index) => (
                      <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25}
                        class={
                          "flex-row items-center gap-1.5 rounded-[7px] transition duration-150 " +
                          (s.gitSelectedPath() === file().path ? "bg-accent-weak" : "hover:bg-surface-2")
                        }
                      >
                        <View
                          class="flex-1 flex-row items-center gap-1.5 px-2 py-[6px]"
                          style={{ minWidth: 0 }}
                          role="button"
                          accessibilityLabel={t("action.viewDiffFor", { path: file().path })}
                          onPress={() => void s.selectGitFile(file().path)}
                          testID={"git-file-" + file().path}
                        >
                          <Chip label={fileBadge(file())} tone={fileTone(file())} />
                          <View class="flex-col flex-1" style={{ minWidth: 0 }}>
                            <Text class="font-mono text-[11.5px] text-foreground truncate">{file().path}</Text>
                            <If when={!!file().oldPath && file().oldPath !== ""}>
                              <Text class="font-mono text-[10.5px] text-faint truncate">← {file().oldPath}</Text>
                            </If>
                          </View>
                        </View>
                        <View class="flex-row items-center gap-0.5 pr-1" style={{ flexShrink: 0 }}>
                          <If when={file().unstaged}>
                            <IconBtn
                              variant="icon-sm"
                              name="plus"
                              label={t("git.stageFileAria", { path: file().path })}
                              size={12}
                              disabled={s.gitBusy()}
                              onPress={() => void s.stageGitPath(file().path, true)}
                              testID={"git-stage-" + file().path}
                            />
                          </If>
                          <If when={file().staged}>
                            <IconBtn
                              variant="icon-sm"
                              name="x"
                              label={t("git.unstageFile", { path: file().path })}
                              size={12}
                              disabled={s.gitBusy()}
                              onPress={() => void s.stageGitPath(file().path, false)}
                              testID={"git-unstage-" + file().path}
                            />
                          </If>
                        </View>
                      </EntryView>
                    )}
                  </Each>
                </View>
              </Scroll>
            </If>

            <If when={s.gitTab() === "branches"}>
              <View class="flex-row items-center gap-1.5 border-b border-border px-2 py-1.5">
                <NativeInput
                  value={s.gitNewBranch()}
                  onChange={(e) => s.gitNewBranch.set(e.value)}
                  autoCorrect={false}
                  autoCapitalize="none"
                  placeholder={t("git.newBranchPlaceholder")}
                  accessibilityLabel={t("git.newBranchNameLabel")}
                  testID="git-branch-input"
                  style={{ height: 30, flex: 1 }}
                />
                <Btn
                  variant="primary"
                  disabled={s.gitBranchBusy() || s.gitNewBranch().trim() === ""}
                  onPress={() => void s.createGitBranch()}
                  testID="git-branch-create"
                >
                  <Text class="text-[11.5px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("action.new")}</Text>
                </Btn>
              </View>
              <Scroll class="flex-1" style={{ minHeight: 0 }}>
                <View class="flex-col gap-[2px] p-1.5">
                  <If when={s.gitBranchesBusy() && !s.gitBranches()}>
                    <Text class="text-[12px] text-muted-foreground p-3">{t("git.loadingBranches")}</Text>
                  </If>
                  <If when={!s.gitBranchesBusy() && branches().length === 0}>
                    <Text class="text-[12px] text-muted-foreground p-3">{t("git.noBranches")}</Text>
                  </If>
                  <Each of={branches()} key={(b) => b.name}>
                    {(branch, index) => (
                      <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><View
                        class={
                          "flex-col gap-0.5 rounded-[7px] px-2 py-[6px] transition duration-150 " +
                          (s.gitSelectedBranch() === branch().name ? "bg-accent-weak" : "hover:bg-surface-2")
                        }
                        role="button"
                        accessibilityLabel={t("git.viewBranch", { name: branch().name })}
                        onPress={() => s.gitSelectedBranch.set(branch().name)}
                        testID={"git-branch-" + branch().name}
                      >
                        <View class="flex-row items-center gap-1.5">
                          <View class={branch().isCurrent ? "text-accent" : "text-faint"}>
                            <Icon name="git-branch" size={12} />
                          </View>
                          <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{branch().name}</Text>
                          <If when={branch().isCurrent}>
                            <Chip label={t("common.current")} tone="accent" />
                          </If>
                        </View>
                        <Text class="text-[10.5px] text-faint truncate">
                          {branch().shortSha} · {branch().subject || t("git.noCommitsLabel")}
                        </Text>
                      </View></EntryView>
                    )}
                  </Each>
                </View>
              </Scroll>
            </If>

            <If when={s.gitTab() === "history"}>
              <Scroll class="flex-1" style={{ minHeight: 0 }}>
                <View class="flex-col gap-[2px] p-1.5">
                  <If when={s.gitLogBusy() && !s.gitLog()}>
                    <Text class="text-[12px] text-muted-foreground p-3">{t("git.loadingHistory")}</Text>
                  </If>
                  <If when={!s.gitLogBusy() && commits().length === 0}>
                    <Text class="text-[12px] text-muted-foreground p-3">{t("git.noCommitsHistory")}</Text>
                  </If>
                  <Each of={commits()} key={(c) => c.sha}>
                    {(commit, index) => (
                      <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><View
                        class={
                          "flex-col gap-0.5 rounded-[7px] px-2 py-[6px] transition duration-150 " +
                          (s.gitSelectedCommit() === commit().sha ? "bg-accent-weak" : "hover:bg-surface-2")
                        }
                        role="button"
                        accessibilityLabel={t("git.viewCommit", { sha: commit().shortSha })}
                        onPress={() => void s.selectGitCommit(commit().sha)}
                        testID={"git-commit-item-" + commit().shortSha}
                      >
                        <View class="flex-row items-center gap-1.5">
                          <View class="text-faint">
                            <Icon name="git-commit-horizontal" size={12} />
                          </View>
                          <Text class="text-[11.5px] text-foreground flex-1 truncate">{commit().subject}</Text>
                        </View>
                        <View class="flex-row items-center gap-1.5">
                          <Text class="font-mono text-[10px] text-accent">{commit().shortSha}</Text>
                          <Text class="text-[10.5px] text-faint flex-1 truncate">
                            {commit().author} · {commitTime(commit().time)}
                          </Text>
                          <If when={commit().refs !== ""}>
                            <Text class="text-[10px] text-faint truncate" style={{ maxWidth: 110 }}>{commit().refs}</Text>
                          </If>
                        </View>
                      </View></EntryView>
                    )}
                  </Each>
                </View>
              </Scroll>
            </If>
          </View>

          <Scroll class="flex-1" style={{ minHeight: 0 }}>
            <SwitchView identity={s.gitTab() + ":" + (s.gitTab() === "changes" ? s.gitSelectedPath() : s.gitTab() === "branches" ? s.gitSelectedBranch() : s.gitSelectedCommit())} preset={DETAIL_IN} testID="git-detail-motion" class="flex-col gap-3 p-4" style={{ maxWidth: 960 }}>
              <If when={s.gitTab() === "changes"}>
                <View class="flex-col gap-2">
                  <View class="flex-row items-center gap-1.5">
                    <Btn
                      variant="pill"
                      disabled={s.gitAiBusy() !== "" || files().length === 0}
                      onPress={() => void s.reviewGitDiff()}
                      testID="git-ai-review"
                    >
                      <Icon name="sparkles" size={11} />
                      <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
                        {s.gitAiBusy() === "review" ? t("status.reviewingTitle") : t("action.aiReviewChanges")}
                      </Text>
                    </Btn>
                    <Btn
                      variant="pill"
                      active={s.gitAiReviewScope() === "all"}
                      onPress={() => s.setGitReviewScope("all")}
                      testID="git-ai-review-scope-all"
                    >
                      <Text class="text-[11px] text-foreground">{t("common.allChanges")}</Text>
                    </Btn>
                    <Btn
                      variant="pill"
                      active={s.gitAiReviewScope() === "staged"}
                      onPress={() => s.setGitReviewScope("staged")}
                      testID="git-ai-review-scope-staged"
                    >
                      <Text class="text-[11px] text-foreground">{t("git.stagedOnly")}</Text>
                    </Btn>
                    <View class="flex-1" />
                    <If when={!!s.gitAiReview()}>
                      <Btn variant="pill" onPress={() => s.clearGitAiReview()} testID="git-ai-review-close">
                        <Text class="text-[11px] text-foreground">{t("action.clearResults")}</Text>
                      </Btn>
                    </If>
                  </View>
                  <If when={s.gitAiBusy() === "review"}>
                    <Text class="text-[12px] text-muted-foreground">{t("git.aiReviewingChanges")}</Text>
                  </If>
                  <If when={!!s.gitAiReview()}>
                    <EntryView preset={CARD_IN}
                      class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3 py-2.5"
                      testID="git-ai-review-result"
                    >
                      <View class="flex-row items-center gap-1.5">
                        <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>
                          {t("verify.aiReviewResults")}
                        </Text>
                        <Text class="text-[11px] text-faint">
                          {s.gitAiReviewScope() === "staged" ? t("git.stagedOnly") : t("common.allChanges")}
                        </Text>
                        <If when={s.gitAiReview()!.truncated}>
                          <Text class="text-[11px] text-warning">{t("git.diffTruncated")}</Text>
                        </If>
                      </View>
                      <Text class="text-[12px] text-foreground" style={{ lineHeight: 18 }}>
                        {s.gitAiReview()!.summary}
                      </Text>
                      <If when={s.gitAiReview()!.issues.length === 0}>
                        <Text class="text-[11.5px] text-muted-foreground">{t("verify.noObviousIssues")}</Text>
                      </If>
                      <Each of={s.gitAiReview()!.issues} key="index">
                        {(issue) => (
                          <View class="flex-col gap-1 rounded-[8px] border border-border bg-background px-2.5 py-2">
                            <View class="flex-row items-center gap-1.5">
                              <Chip label={severityLabel(issue().severity)} tone={severityTone(issue().severity)} />
                              <Text class="font-mono text-[11px] text-faint flex-1 truncate">
                                {issue().path}
                                {issue().line !== null && issue().line !== undefined ? ":" + issue().line : ""}
                              </Text>
                            </View>
                            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>
                              {issue().title}
                            </Text>
                            <If when={issue().detail !== ""}>
                              <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
                                {issue().detail}
                              </Text>
                            </If>
                          </View>
                        )}
                      </Each>
                    </EntryView>
                  </If>
                </View>
                <If when={!s.gitSelectedPath()}>
                  <View class="flex-col items-center gap-2 pt-10">
                    <View class="text-faint">
                      <Icon name="file" size={28} />
                    </View>
                    <Text class="text-[12.5px] text-muted-foreground">{t("git.selectFileForDiffHint")}</Text>
                  </View>
                </If>
                <If when={!!s.gitSelectedPath()}>
                  <View class="flex-row items-center gap-2">
                    <Text class="font-mono text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>
                      {s.gitSelectedPath()}
                    </Text>
                    <If when={!!selectedFile() && selectedFile()!.untracked}>
                      <Chip label={t("git.untracked")} tone="success" />
                    </If>
                    <If when={!!selectedFile() && selectedFile()!.staged}>
                      <Chip label={t("status.staged")} tone="accent" />
                    </If>
                    <If when={!!selectedFile() && selectedFile()!.unstaged && !selectedFile()!.untracked}>
                      <Chip label={t("git.unstaged")} tone="warning" />
                    </If>
                    <If when={!!selectedFile() && selectedFile()!.unstaged}>
                      <Btn
                        variant="pill"
                        disabled={s.gitBusy()}
                        onPress={() => void s.stageGitPath(selectedFile()!.path, true)}
                        testID="git-stage-selected"
                      >
                        <Text class="text-[11px] text-foreground">{t("action.stage")}</Text>
                      </Btn>
                    </If>
                    <If when={!!selectedFile() && selectedFile()!.staged}>
                      <Btn
                        variant="pill"
                        disabled={s.gitBusy()}
                        onPress={() => void s.stageGitPath(selectedFile()!.path, false)}
                        testID="git-unstage-selected"
                      >
                        <Text class="text-[11px] text-foreground">{t("git.unstage")}</Text>
                      </Btn>
                    </If>
                    <If when={!!selectedFile() && selectedFile()!.unstaged}>
                      <Btn
                        variant="pill"
                        disabled={s.gitBusy() || s.gitDiscardBusy()}
                        onPress={() => s.requestDiscardGit(selectedFile()!.path)}
                        testID="git-discard-btn"
                      >
                        <Icon name="undo-2" size={11} />
                        <Text class="text-[11px] text-foreground">{t("action.restore")}</Text>
                      </Btn>
                    </If>
                  </View>
                  <View class="flex-row items-center gap-1.5">
                    <Btn
                      variant="pill"
                      disabled={s.gitAiBusy() !== "" || s.gitDiffBusy()}
                      onPress={() => void s.explainGitFile(selectedFile()!.path)}
                      testID="git-ai-explain"
                    >
                      <Icon name="sparkles" size={11} />
                      <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
                        {s.gitAiBusy() === "explain" ? t("status.explaining") : t("action.aiExplainFile")}
                      </Text>
                    </Btn>
                    <If when={!!s.gitAiExplanation() && s.gitAiExplainKind() === "file"}>
                      <Btn variant="pill" onPress={() => s.clearGitAiExplanation()} testID="git-ai-explain-close">
                        <Text class="text-[11px] text-foreground">{t("action.hideExplanation")}</Text>
                      </Btn>
                    </If>
                  </View>
                  <If when={s.gitAiBusy() === "explain" && s.gitAiExplainKind() === "file"}>
                    <Text class="text-[12px] text-muted-foreground">{t("git.aiExplainingDiff")}</Text>
                  </If>
                  <If when={!!s.gitAiExplanation() && s.gitAiExplainKind() === "file"}>
                    <EntryView preset={CARD_IN}
                      class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-2.5"
                      testID="git-ai-explain-result"
                    >
                      <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>
                        {t("common.aiExplanation")}
                      </Text>
                      <Each of={s.gitAiExplanation()!.split("\n")} key="index">
                        {(line) => (
                          <Text class="text-[12px] text-foreground" style={{ lineHeight: 18 }}>
                            {line()}
                          </Text>
                        )}
                      </Each>
                    </EntryView>
                  </If>
                  <If when={!!selectedFile() && s.gitDiscardConfirm() === selectedFile()!.path}>
                    <EntryView preset={CARD_IN} class="flex-col gap-2 rounded-[10px] border border-danger bg-danger-weak px-3 py-2.5">
                      <Text class="text-[12px] text-foreground" style={{ lineHeight: 18 }}>
                        {selectedFile()!.untracked
                          ? t("git.deleteUntrackedConfirm")
                          : t("git.discardUnstagedConfirm")}
                      </Text>
                      <View class="flex-row items-center gap-1.5">
                        <Btn
                          variant="danger"
                          disabled={s.gitDiscardBusy()}
                          onPress={() => void s.discardGitPath(selectedFile()!.path)}
                          testID="git-discard-confirm"
                        >
                          <Text class="text-[11.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
                            {s.gitDiscardBusy() ? t("status.restoring") : t("action.confirmRestore")}
                          </Text>
                        </Btn>
                        <Btn
                          variant="pill"
                          disabled={s.gitDiscardBusy()}
                          onPress={() => s.cancelDiscardGit()}
                          testID="git-discard-cancel"
                        >
                          <Text class="text-[11.5px] text-foreground">{t("action.cancel")}</Text>
                        </Btn>
                      </View>
                    </EntryView>
                  </If>
                  <If when={s.gitDiffBusy()}>
                    <Text class="text-[12px] text-muted-foreground">{t("status.loadingDiff")}</Text>
                  </If>
                  <If when={!s.gitDiffBusy() && s.gitDiff() === null}>
                    <Text class="text-[12px] text-muted-foreground">{t("git.noDiffToDisplay")}</Text>
                  </If>
                  <If when={!s.gitDiffBusy() && s.gitDiff() !== null}>
                    <If when={s.gitDiff()!.truncated}>
                      <Text class="text-[11px] text-warning">{t("git.diffTruncatedHint")}</Text>
                    </If>
                    <If when={s.gitDiff()!.staged !== ""}>
                      <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-2.5">
                        <View class="flex-row items-center gap-1.5">
                          <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>
                            {t("status.staged")}
                          </Text>
                          <Text class="font-mono text-[11px] text-success">+{stagedStats().additions}</Text>
                          <Text class="font-mono text-[11px] text-danger">-{stagedStats().deletions}</Text>
                        </View>
                        <View class="flex-col">
                          <DiffLines text={() => s.gitDiff()?.staged || ""} />
                        </View>
                      </View>
                    </If>
                    <If when={s.gitDiff()!.unstaged !== ""}>
                      <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-2.5">
                        <View class="flex-row items-center gap-1.5">
                          <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>
                            {s.gitDiff()!.untracked ? t("git.untrackedFile") : t("git.unstagedChanges")}
                          </Text>
                          <Text class="font-mono text-[11px] text-success">+{unstagedStats().additions}</Text>
                          <Text class="font-mono text-[11px] text-danger">-{unstagedStats().deletions}</Text>
                        </View>
                        <View class="flex-col">
                          <DiffLines text={() => s.gitDiff()?.unstaged || ""} />
                        </View>
                      </View>
                    </If>
                    <If when={s.gitDiff()!.staged === "" && s.gitDiff()!.unstaged === ""}>
                      <Text class="text-[12px] text-muted-foreground">{t("git.noDiffToDisplay")}</Text>
                    </If>
                  </If>
                </If>
              </If>

              <If when={s.gitTab() === "branches"}>
                <If when={!selectedBranch()}>
                  <View class="flex-col items-center gap-2 pt-10">
                    <View class="text-faint">
                      <Icon name="git-branch" size={28} />
                    </View>
                    <Text class="text-[12.5px] text-muted-foreground">{t("git.branchSelectHint")}</Text>
                  </View>
                </If>
                <If when={!!selectedBranch()}>
                  <View class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3 py-3">
                    <View class="flex-row items-center gap-2">
                      <View class="text-accent">
                        <Icon name="git-branch" size={15} />
                      </View>
                      <Text class="font-mono text-[13px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>
                        {selectedBranch()!.name}
                      </Text>
                      <If when={selectedBranch()!.isCurrent}>
                        <Chip label={t("git.currentBranch")} tone="accent" />
                      </If>
                      <Btn
                        variant="primary"
                        disabled={selectedBranch()!.isCurrent || s.gitBranchBusy()}
                        onPress={() => void s.switchGitBranch(selectedBranch()!.name)}
                        testID="git-branch-switch"
                      >
                        <Text class="text-[11.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
                          {s.gitBranchBusy() ? t("status.switching") : t("action.switchBranch")}
                        </Text>
                      </Btn>
                    </View>
                    <Text class="text-[11.5px] text-muted-foreground">
                      {selectedBranch()!.upstream ? t("common.tracking", { u: selectedBranch()!.upstream }) : t("git.noUpstream")}
                    </Text>
                    <View class="flex-col gap-1 rounded-[8px] border border-border bg-background px-2.5 py-2">
                      <Text class="text-[11px] text-faint">{t("git.latestCommit")}</Text>
                      <Text class="text-[12px] text-foreground">{selectedBranch()!.subject || t("git.noCommitsLabel")}</Text>
                      <Text class="font-mono text-[10.5px] text-faint">
                        {selectedBranch()!.shortSha} · {commitTime(selectedBranch()!.time)}
                      </Text>
                    </View>
                    <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 17 }}>
                      {t("git.switchBranchDesc")}
                    </Text>
                  </View>
                </If>
              </If>

              <If when={s.gitTab() === "history"}>
                <If when={!s.gitSelectedCommit()}>
                  <View class="flex-col items-center gap-2 pt-10">
                    <View class="text-faint">
                      <Icon name="git-commit-horizontal" size={28} />
                    </View>
                    <Text class="text-[12.5px] text-muted-foreground">{t("git.selectCommitHint")}</Text>
                  </View>
                </If>
                <If when={!!s.gitSelectedCommit() && s.gitCommitDetailBusy()}>
                  <Text class="text-[12px] text-muted-foreground">{t("git.loadingCommitDetails")}</Text>
                </If>
                <If when={!!s.gitSelectedCommit() && !s.gitCommitDetailBusy() && s.gitCommitDetail() === null}>
                  <Text class="text-[12px] text-muted-foreground">{t("git.commitDetailsUnavailable")}</Text>
                </If>
                <If when={!!s.gitCommitDetail()}>
                  <EntryView preset={DETAIL_IN} class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3 py-3">
                    <View class="flex-row items-center gap-2">
                      <Chip label={s.gitCommitDetail()!.shortSha} tone="accent" />
                      <Text class="text-[13px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>
                        {s.gitCommitDetail()!.subject}
                      </Text>
                    </View>
                    <Text class="text-[11.5px] text-muted-foreground">
                      {s.gitCommitDetail()!.author} &lt;{s.gitCommitDetail()!.email}&gt; · {commitTime(s.gitCommitDetail()!.time)}
                    </Text>
                    <If when={s.gitCommitDetail()!.body !== ""}>
                      <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 18 }}>
                        {s.gitCommitDetail()!.body}
                      </Text>
                    </If>
                  </EntryView>
                  <View class="flex-row items-center gap-1.5">
                    <Btn
                      variant="pill"
                      disabled={s.gitAiBusy() !== ""}
                      onPress={() => void s.explainGitCommit(s.gitCommitDetail()!.sha)}
                      testID="git-ai-explain-commit"
                    >
                      <Icon name="sparkles" size={11} />
                      <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
                        {s.gitAiBusy() === "explain" ? t("status.explaining") : t("action.aiExplainCommit")}
                      </Text>
                    </Btn>
                    <If when={!!s.gitAiExplanation() && s.gitAiExplainKind() === "commit"}>
                      <Btn
                        variant="pill"
                        onPress={() => s.clearGitAiExplanation()}
                        testID="git-ai-explain-commit-close"
                      >
                        <Text class="text-[11px] text-foreground">{t("action.hideExplanation")}</Text>
                      </Btn>
                    </If>
                  </View>
                  <If when={s.gitAiBusy() === "explain" && s.gitAiExplainKind() === "commit"}>
                    <Text class="text-[12px] text-muted-foreground">{t("git.aiExplainingCommit")}</Text>
                  </If>
                  <If when={!!s.gitAiExplanation() && s.gitAiExplainKind() === "commit"}>
                    <EntryView preset={CARD_IN}
                      class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-2.5"
                      testID="git-ai-explain-commit-result"
                    >
                      <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>
                        {t("common.aiExplanation")}
                      </Text>
                      <Each of={s.gitAiExplanation()!.split("\n")} key="index">
                        {(line) => (
                          <Text class="text-[12px] text-foreground" style={{ lineHeight: 18 }}>
                            {line()}
                          </Text>
                        )}
                      </Each>
                    </EntryView>
                  </If>
                  <If when={s.gitCommitDetail()!.files.length > 0}>
                    <View class="flex-col gap-1 rounded-[10px] border border-border bg-surface px-3 py-2.5">
                      <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>
                        {t("git.changedFilesLabel", { n: s.gitCommitDetail()!.files.length })}
                      </Text>
                      <Each of={s.gitCommitDetail()!.files} key="index">
                        {(file, index) => (
                          <View class="flex-row items-center gap-2 py-[2px]">
                            <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{file().path}</Text>
                            <If when={file().additions !== null}>
                              <Text class="font-mono text-[11px] text-success">+{file().additions}</Text>
                            </If>
                            <If when={file().deletions !== null}>
                              <Text class="font-mono text-[11px] text-danger">-{file().deletions}</Text>
                            </If>
                          </View>
                        )}
                      </Each>
                    </View>
                  </If>
                  <If when={s.gitCommitDetail()!.diff !== ""}>
                    <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-2.5">
                      <If when={s.gitCommitDetail()!.truncated}>
                        <Text class="text-[11px] text-warning">{t("git.diffTruncatedHint")}</Text>
                      </If>
                      <View class="flex-col">
                        <DiffLines text={() => s.gitCommitDetail()?.diff || ""} />
                      </View>
                    </View>
                  </If>
                </If>
              </If>
            </SwitchView>
          </Scroll>
        </View>
      </If>
    </PageView>
  );
}
