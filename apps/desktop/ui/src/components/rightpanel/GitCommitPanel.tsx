import { computed, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import { inputClass, Btn } from "../../ui/primitives";
import { PanelSection, RightPanel } from "./RightPanel";

/** Git right panel: staged files summary and the commit composer. */
export function GitCommitPanel(props: { state: AppState }) {
  const s = props.state;
  const staged = computed(() => (s.gitStatus()?.files || []).filter((f) => f.staged));
  const unstaged = computed(() => (s.gitStatus()?.files || []).filter((f) => !f.staged));
  return (
    <RightPanel
      testID="right-panel-git"
      title="提交"
      subtitle={() => s.gitStatus()?.branch || ""}
      onClose={() => s.toggleRightPanel("git")}
    >
      <View class="flex-col">
        <PanelSection title="已暂存文件" extra={() => String(staged().length)}>
          <If when={staged().length === 0}>
            <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
              还没有暂存的文件。在左侧文件列表点击 + 暂存要提交的改动。
            </Text>
          </If>
          <Each of={staged()} key={(file) => file.path}>
            {(file) => (
              <View class="flex-row items-center gap-1.5 py-[3px]">
                <View class="rounded-[4px] bg-accent-weak px-[5px] py-[1px]">
                  <Text class="text-accent" style={{ fontSize: 10, fontWeight: 550 }}>
                    {file().untracked ? "A" : file().index.trim() || file().status.trim() || "M"}
                  </Text>
                </View>
                <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{file().path}</Text>
              </View>
            )}
          </Each>
          <If when={unstaged().length > 0}>
            <Text class="text-[11px] text-faint mt-1.5">还有 {unstaged().length} 个未暂存的变更不会进入本次提交。</Text>
          </If>
        </PanelSection>

        <PanelSection title="提交信息">
          <View class="flex-col gap-2">
            <Btn
              variant="pill"
              disabled={s.gitAiBusy() !== "" || staged().length === 0}
              onPress={() => void s.generateGitCommitMessage()}
              testID="git-ai-message"
            >
              <Icon name="sparkles" size={11} />
              <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
                {s.gitAiBusy() === "message" ? "生成中…" : "AI 生成提交信息"}
              </Text>
            </Btn>
            <Input
              value={s.gitCommitMessage()}
              onChange={(e) => s.gitCommitMessage.set(e.value)}
              placeholder="提交信息，例如：feat: 更新组件"
              accessibilityLabel="提交信息"
              testID="git-commit-message"
              multiline
              class={inputClass}
              style={{ minHeight: 72, maxHeight: 140, paddingVertical: 8 }}
            />
            <Btn
              variant="primary"
              disabled={s.gitCommitBusy() || staged().length === 0 || s.gitCommitMessage().trim() === ""}
              onPress={() => void s.commitGit()}
              testID="git-commit"
            >
              <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
                {s.gitCommitBusy() ? "提交中…" : `提交已暂存 (${staged().length})`}
              </Text>
            </Btn>
          </View>
        </PanelSection>
      </View>
    </RightPanel>
  );
}
