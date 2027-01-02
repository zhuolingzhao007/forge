import { Text, View, signal } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import { confirmModeLabel } from "../../lib/timeline";
import { CONFIRM_MODE_GUIDE, PIPELINE_GUIDE } from "../../lib/teamConcepts";
import { CONVERSATION_COLUMN_OUTER_WIDTH } from "../../lib/conversationLayout";
import { pipelineLabel } from "../../ui/format";
import { ChoicePopover, OptionRow } from "../../ui/choice";
import { COLOR_MOTION_CLASS, DETAIL_IN } from "../../ui/motion";
import { EntryView } from "../../ui/MotionView";
import { SegmentedChoice } from "../../ui/primitives";
import { t } from "../../i18n";
import { allowsTeamExecution, normalizeScope } from "../../lib/scope";

function dropdownTrigger(label: string, icon: string, testID: string) {
  return (
    <View
      class={`flex-row items-center gap-1.5 rounded-lg border border-border bg-surface px-2.5 py-1 hover:bg-surface-2 ${COLOR_MOTION_CLASS}`}
      role="button"
      accessibilityLabel={label}
      testID={testID}
      style={{ minWidth: 0 }}
    >
      <View class="text-muted-foreground shrink-0">
        <Icon name={icon} size={12} />
      </View>
      <Text class="text-xs text-foreground truncate">{label}</Text>
      <View class="text-faint shrink-0">
        <Icon name="chevron-down" size={12} />
      </View>
    </View>
  );
}

export function ExecutionChoice(props: {
  s: Pick<
    AppState,
    "executionMode" | "setExecutionMode" | "teamPipeline" | "setTeamPipeline" |
    "missionConfirmMode" | "setMissionConfirmMode" | "settings"
  >;
}) {
  const s = props.s;
  const pipeline = s.teamPipeline;
  const openMenu = signal<"pipeline" | "supervision" | null>(null);
  const scope = () => normalizeScope(s.settings().scope);
  const teamAllowed = () => allowsTeamExecution(scope());
  const mode = () => (!teamAllowed() && s.executionMode() === "team" ? "auto" : s.executionMode());

  return (
    <View
      class="flex-row items-center justify-center w-full px-4 pt-2 pb-1 shrink-0"
      style={{ maxWidth: CONVERSATION_COLUMN_OUTER_WIDTH, alignSelf: "center" }}
    >
      <View class="flex-row items-stretch gap-2 w-full" style={{ flexWrap: "nowrap" }}>
        <SegmentedChoice
          options={[
            { value: "auto", label: t("chat.executionAuto") },
            { value: "single", label: t("chat.executionSingle") },
            ...(teamAllowed() ? [{ value: "team", label: t("chat.executionTeam") }] : []),
          ]}
          label={t("chat.executionMode")}
          testIDPrefix="execution"
          value={mode()}
          onChange={(mode) => {
            if (mode === "auto" || mode === "single" || (mode === "team" && teamAllowed())) s.setExecutionMode(mode);
          }}
        />
        <If when={teamAllowed() && mode() === "team"}>
          <EntryView preset={DETAIL_IN} class="flex-row items-stretch gap-2" style={{ flexWrap: "nowrap" }}>
          <ChoicePopover
            open={openMenu() === "pipeline"}
            onOpenChange={(v) => openMenu.set(v ? "pipeline" : null)}
            placement="top"
            align="start"
            width={320}
            listMaxHeight={264}
            trigger={dropdownTrigger(t("common.modeLabel", { mode: pipelineLabel(pipeline()) }), "git-branch", "mission-pipeline-cycle")}
          >
            <Each of={PIPELINE_GUIDE} key={(item) => item.id}>
              {(item) => (
                <OptionRow
                  title={t(item().label)}
                  description={t(item().summary)}
                  selected={pipeline() === item().id}
                  testID={"pipeline-option-" + item().id}
                  onPress={() => {
                    s.setTeamPipeline(item().id);
                    openMenu.set(null);
                  }}
                />
              )}
            </Each>
          </ChoicePopover>
          <ChoicePopover
            open={openMenu() === "supervision"}
            onOpenChange={(v) => openMenu.set(v ? "supervision" : null)}
            placement="top"
            align="start"
            width={320}
            listMaxHeight={264}
            trigger={dropdownTrigger(t("mission.supervisionLabel", { mode: confirmModeLabel(s.missionConfirmMode()) }), "shield-check", "mission-supervision-cycle")}
          >
            <Each of={CONFIRM_MODE_GUIDE} key={(item) => item.value}>
              {(item) => (
                <OptionRow
                  title={t(item().title)}
                  description={t(item().desc)}
                  badge={item().badge ? t(item().badge!) : undefined}
                  selected={s.missionConfirmMode() === item().value}
                  testID={"supervision-option-" + item().value}
                  onPress={() => {
                    void s.setMissionConfirmMode(item().value);
                    openMenu.set(null);
                  }}
                />
              )}
            </Each>
          </ChoicePopover>
          </EntryView>
        </If>
      </View>
    </View>
  );
}
