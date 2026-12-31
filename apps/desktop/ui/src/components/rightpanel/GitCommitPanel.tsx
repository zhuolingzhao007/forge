import { computed, Text, View } from "nsh";
import { Textarea } from "../../ui/input";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import { Btn } from "../../ui/primitives";
import { PanelSection, RightPanel } from "./RightPanel";
import { t } from "../../i18n";

/** Git right panel: staged files summary and the commit composer. */
export function GitCommitPanel(props: { state: AppState }) {
  const s = props.state;
  const staged = computed(() => (s.gitStatus()?.files || []).filter((f) => f.staged));
  const unstaged = computed(() => (s.gitStatus()?.files || []).filter((f) => !f.staged));
  return (
    <RightPanel
      testID="right-panel-git"
      title={t("git.commit")}
      subtitle={() => s.gitStatus()?.branch || ""}
      onClose={() => s.toggleRightPanel("git")}
    >
      <View class="flex-col">
        <PanelSection title={t("git.stagedFiles")} extra={() => String(staged().length)}>
          <If when={staged().length === 0}>
            <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
              {t("git.noStagedFilesHint")}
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
            <Text class="text-[11px] text-faint mt-1.5">{t("git.unstagedExcludedNote", { count: unstaged().length })}</Text>
          </If>
        </PanelSection>

        <PanelSection title={t("git.commitMessageLabel")}>
          <View class="flex-col gap-2">
            <Btn
              variant="pill"
              disabled={s.gitAiBusy() !== "" || staged().length === 0}
              onPress={() => void s.generateGitCommitMessage()}
              testID="git-ai-message"
            >
              <Icon name="sparkles" size={11} />
              <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
                {s.gitAiBusy() === "message" ? t("status.generating") : t("git.aiCommitMessage")}
              </Text>
            </Btn>
            <Textarea
              value={s.gitCommitMessage()}
              onChange={(e) => s.gitCommitMessage.set(e.value)}
              placeholder={t("git.commitMessagePlaceholder")}
              accessibilityLabel={t("git.commitMessageLabel")}
              testID="git-commit-message"
              style={{ minHeight: 72, maxHeight: 140, paddingVertical: 8 }}
            />
            <Btn
              variant="primary"
              disabled={s.gitCommitBusy() || staged().length === 0 || s.gitCommitMessage().trim() === ""}
              onPress={() => void s.commitGit()}
              testID="git-commit"
            >
              <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
                {s.gitCommitBusy() ? t("status.committing") : t("git.commitStagedCount", { count: staged().length })}
              </Text>
            </Btn>
          </View>
        </PanelSection>
      </View>
    </RightPanel>
  );
}
