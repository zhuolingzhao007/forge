import { effect, Scroll, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { GitFileStatus } from "../types";
import { diffLineClass, parseDiffLines } from "../lib/diff";
import { NoticeBar, PageHeader, PageView } from "../ui/page";
import { Btn, Chip, IconBtn, inputClass } from "../ui/primitives";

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

/** Project Git panel: branch status, changed files, per-file diff, stage/unstage and commit. */
export function GitView(props: { state: AppState }) {
  const s = props.state;
  const files = () => (s.gitStatus() ? s.gitStatus()!.files : []);
  const stagedCount = () => files().filter((f) => f.staged).length;
  const selectedFile = () => files().find((f) => f.path === s.gitSelectedPath()) || null;
  const sub = () => {
    const st = s.gitStatus();
    if (!st) return "status · diff · stage · commit";
    const track = st.upstream ? ` → ${st.upstream}` : "";
    return `${st.branch}${track} · ${stagedCount()} 已暂存 / ${files().length} 变更`;
  };
  effect(() => {
    if (s.nav() === "git") {
      const pid = s.project() ? s.project()!.id : "";
      // reload when the page opens or the project changes
      pid;
      void s.loadGitStatus();
    }
  });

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
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>刷新</Text>
        </Btn>
      </PageHeader>
      <NoticeBar message={() => s.notice()} />

      <If when={s.project() === null}>
        <View class="flex-col items-center gap-2 pt-10 px-4">
          <View class="text-faint">
            <Icon name="git-branch" size={28} />
          </View>
          <Text class="text-[13px] text-muted-foreground">先在对话页选择项目，再查看该项目的 Git 状态。</Text>
        </View>
      </If>

      <If when={s.project() !== null && s.gitError() !== ""}>
        <View class="flex-col items-center gap-2 pt-10 px-4">
          <View class="text-faint">
            <Icon name="circle-alert" size={28} />
          </View>
          <Text class="text-[13px] text-foreground" style={{ fontWeight: 550 }}>无法读取 Git 状态</Text>
          <Text class="text-[12px] text-muted-foreground">{s.gitError()}</Text>
          <Btn variant="pill" onPress={() => void s.loadGitStatus()} testID="git-retry">
            <Text class="text-[12px] text-foreground">重试</Text>
          </Btn>
        </View>
      </If>

      <If when={s.project() !== null && s.gitError() === ""}>
        <View class="flex-1 flex-row" style={{ minHeight: 0 }}>
          <View class="flex-col border-r border-border bg-surface" style={{ width: 330, flexShrink: 0, minHeight: 0 }}>
            <View class="flex-col gap-1 border-b border-border px-3 py-2.5">
              <View class="flex-row items-center gap-1.5">
                <View class="text-accent">
                  <Icon name="git-branch" size={14} />
                </View>
                <Text class="font-mono text-[12px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                  {s.gitStatus()?.branch || (s.gitBusy() ? "读取中…" : "-")}
                </Text>
                <If when={(s.gitStatus()?.ahead || 0) > 0}>
                  <Chip label={`↑${s.gitStatus()!.ahead}`} tone="accent" />
                </If>
                <If when={(s.gitStatus()?.behind || 0) > 0}>
                  <Chip label={`↓${s.gitStatus()!.behind}`} tone="warning" />
                </If>
              </View>
              <Text class="text-[11px] text-faint truncate">
                {s.gitStatus()?.upstream ? `跟踪 ${s.gitStatus()!.upstream}` : "未设置上游分支"}
                {s.gitStatus()?.truncated ? " · 文件较多，仅显示前 500 个" : ""}
              </Text>
            </View>

            <View class="flex-col gap-2 border-b border-border px-3 py-2.5">
              <Input
                value={s.gitCommitMessage()}
                onChange={(e) => s.gitCommitMessage.set(e.value)}
                placeholder="提交信息，例如：feat: 更新组件"
                accessibilityLabel="提交信息"
                testID="git-commit-message"
                multiline
                class={inputClass}
                style={{ minHeight: 56, maxHeight: 120, paddingVertical: 8 }}
              />
              <Btn
                variant="primary"
                disabled={s.gitCommitBusy() || stagedCount() === 0 || s.gitCommitMessage().trim() === ""}
                onPress={() => void s.commitGit()}
                testID="git-commit"
              >
                <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
                  {s.gitCommitBusy() ? "提交中…" : `提交已暂存 (${stagedCount()})`}
                </Text>
              </Btn>
            </View>

            <Scroll class="flex-1" style={{ minHeight: 0 }}>
              <View class="flex-col gap-[2px] p-1.5">
                <If when={!s.gitBusy() && files().length === 0}>
                  <Text class="text-[12px] text-muted-foreground p-3" style={{ lineHeight: 18 }}>
                    {s.gitStatus() ? "工作区干净，没有待处理的更改。" : "正在读取 Git 状态…"}
                  </Text>
                </If>
                <Each of={files()} key={(f) => f.path}>
                  {(file) => (
                    <View
                      class={
                        "flex-row items-center gap-1.5 rounded-[7px] transition duration-150 " +
                        (s.gitSelectedPath() === file().path ? "bg-accent-weak" : "hover:bg-surface-2")
                      }
                    >
                      <View
                        class="flex-1 flex-row items-center gap-1.5 px-2 py-[6px]"
                        style={{ minWidth: 0 }}
                        role="button"
                        accessibilityLabel={`查看差异 ${file().path}`}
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
                            label={`暂存 ${file().path}`}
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
                            label={`取消暂存 ${file().path}`}
                            size={12}
                            disabled={s.gitBusy()}
                            onPress={() => void s.stageGitPath(file().path, false)}
                            testID={"git-unstage-" + file().path}
                          />
                        </If>
                      </View>
                    </View>
                  )}
                </Each>
              </View>
            </Scroll>
          </View>

          <Scroll class="flex-1" style={{ minHeight: 0 }}>
            <View class="flex-col gap-3 p-4" style={{ maxWidth: 960 }}>
              <If when={!s.gitSelectedPath()}>
                <View class="flex-col items-center gap-2 pt-10">
                  <View class="text-faint">
                    <Icon name="file" size={28} />
                  </View>
                  <Text class="text-[12.5px] text-muted-foreground">选择左侧文件查看差异</Text>
                </View>
              </If>
              <If when={!!s.gitSelectedPath()}>
                <View class="flex-row items-center gap-2">
                  <Text class="font-mono text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>
                    {s.gitSelectedPath()}
                  </Text>
                  <If when={!!selectedFile() && selectedFile()!.untracked}>
                    <Chip label="未跟踪" tone="success" />
                  </If>
                  <If when={!!selectedFile() && selectedFile()!.staged}>
                    <Chip label="已暂存" tone="accent" />
                  </If>
                  <If when={!!selectedFile() && selectedFile()!.unstaged && !selectedFile()!.untracked}>
                    <Chip label="未暂存" tone="warning" />
                  </If>
                </View>
                <If when={s.gitDiffBusy()}>
                  <Text class="text-[12px] text-muted-foreground">正在读取差异…</Text>
                </If>
                <If when={!s.gitDiffBusy() && s.gitDiff() === null}>
                  <Text class="text-[12px] text-muted-foreground">没有可显示的差异。</Text>
                </If>
                <If when={!s.gitDiffBusy() && s.gitDiff() !== null}>
                  <If when={s.gitDiff()!.truncated}>
                    <Text class="text-[11px] text-warning">差异过长，已截断显示。</Text>
                  </If>
                  <If when={s.gitDiff()!.staged !== ""}>
                    <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-2.5">
                      <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>
                        已暂存
                      </Text>
                      <View class="flex-col">
                        <DiffLines text={() => s.gitDiff()?.staged || ""} />
                      </View>
                    </View>
                  </If>
                  <If when={s.gitDiff()!.unstaged !== ""}>
                    <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-2.5">
                      <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>
                        {s.gitDiff()!.untracked ? "未跟踪文件" : "未暂存更改"}
                      </Text>
                      <View class="flex-col">
                        <DiffLines text={() => s.gitDiff()?.unstaged || ""} />
                      </View>
                    </View>
                  </If>
                  <If when={s.gitDiff()!.staged === "" && s.gitDiff()!.unstaged === ""}>
                    <Text class="text-[12px] text-muted-foreground">没有可显示的差异。</Text>
                  </If>
                </If>
              </If>
            </View>
          </Scroll>
        </View>
      </If>
    </PageView>
  );
}
