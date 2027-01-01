import { View, Text } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { ProjectSetup } from "../../state/project";
import { msgKey, t } from "../../i18n";
import { Button, SurfaceCard } from "../../ui/shadcn";
import { COLOR_MOTION_CLASS } from "../../ui/motion";
import { ProjectCard } from "../project/ProjectCard";

const SUGGESTION_CARDS = [
  { label: msgKey("onboarding.fixBugOption"), prompt: msgKey("chat.suggestPromptFix"), icon: "circle-alert", hint: msgKey("mission.findRootCauseStep"), testID: "suggest-fix" },
  { label: msgKey("onboarding.addFeatureOption"), prompt: msgKey("chat.suggestPromptFeature"), icon: "sparkles", hint: msgKey("mission.fullImplDesc"), testID: "suggest-feature" },
  { label: msgKey("common.refactorModule"), prompt: msgKey("chat.suggestPromptRefactor"), icon: "git-branch", hint: msgKey("mission.splitAndTestAction"), testID: "suggest-refactor" },
  { label: msgKey("action.explainCode"), prompt: msgKey("chat.suggestPromptExplain"), icon: "code", hint: msgKey("graph.structureWalkthroughDesc"), testID: "suggest-explain" },
];
const SUGGESTION_ROWS = [SUGGESTION_CARDS.slice(0, 2), SUGGESTION_CARDS.slice(2, 4)];

export function NewTaskWelcome(props: {
  s: ProjectSetup & Pick<AppState, "openOnboarding" | "project" | "requestRemoveProject">;
  onSuggest: (prompt: string) => void;
  onDescribe: () => void;
}) {
  return (
    <View class="w-full flex-col items-center gap-6 pt-2">
      <View class="w-full flex-col items-center gap-1">
        <Text class="text-xl text-foreground text-center font-semibold">
          {t("chat.welcomePrompt")}
        </Text>
        <Text class="text-xs text-muted-foreground text-center leading-5">
          {t("chat.welcomeSubtitle")}
        </Text>
      </View>

      <View class="w-full flex-col gap-3">
        <View class="flex-row items-center justify-between px-1">
          <Text class="text-xs text-muted-foreground font-medium">{t("chat.suggestionSectionTitle")}</Text>
          <Button
            variant="ghost"
            size="sm"
            onPress={() => props.s.openOnboarding()}
            testID="onboarding-open-empty"
            class="rounded-lg px-2 gap-1 text-muted-foreground hover:text-foreground hover:bg-surface-2"
          >
            <Icon name="sparkles" size={12} />
            <Text class="text-xs text-muted-foreground">{t("action.viewOnboarding")}</Text>
          </Button>
        </View>
        <Each of={SUGGESTION_ROWS} key={(row) => row[0].label}>
          {(row) => (
            <View class="flex-row justify-center gap-3">
              <Each of={row()} key={(x) => x.label}>
                {(item) => (
                  <SurfaceCard
                    flush
                    class={`flex-col flex-1 overflow-hidden rounded-xl border border-border bg-surface hover:border-accent ${COLOR_MOTION_CLASS}`}
                    style={{ minWidth: 0 }}
                  >
                    <View
                      onPress={() => props.onSuggest(t(item().prompt))}
                      role="button"
                      accessibilityLabel={t(item().label)}
                      testID={item().testID}
                      class={`flex-row items-center gap-3 px-4 py-3 hover:bg-surface-2 ${COLOR_MOTION_CLASS}`}
                    >
                      <View class="items-center justify-center w-8 h-8 rounded-lg bg-accent-weak text-accent shrink-0">
                        <Icon name={item().icon} size={16} />
                      </View>
                      <View class="flex-col flex-1 min-w-0 gap-1">
                        <Text class="text-sm text-foreground truncate font-medium">{t(item().label)}</Text>
                        <Text class="text-xs text-muted-foreground truncate">{t(item().hint)}</Text>
                      </View>
                    </View>
                  </SurfaceCard>
                )}
              </Each>
            </View>
          )}
        </Each>
      </View>

      <If when={props.s.project()} else={
        <Text class="text-xs text-muted-foreground text-center" style={{ width: "100%" }}>{t("onboarding.pickProjectDesc")}</Text>
      }>
        <ProjectCard
          state={props.s}
          describe={props.onDescribe}
        />
      </If>
    </View>
  );
}
