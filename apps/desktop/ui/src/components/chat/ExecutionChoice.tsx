import { Text, View } from "nsh";
import type { AppState } from "../../store";
import { t } from "../../i18n";
import { autonomyForMode } from "../../lib/timeline";
import { autonomyShortLabel, PIPELINE_GUIDE, pipelineGuide } from "../../lib/teamConcepts";
import { pipelineLabel } from "../../ui/format";
import { SwitchView } from "../../ui/MotionView";
import { SegmentedChoice } from "../../ui/primitives";
import { Button } from "../../ui/shadcn";

export function ExecutionChoice(props: { s: Pick<AppState, "executionMode" | "teamPipeline" | "missionConfirmMode" | "setMissionConfirmMode"> }) {
  const s = props.s;
  const pipeline = s.teamPipeline;
  const supervisionLabel = () => {
    if (pipeline() === "quick") {
      return s.missionConfirmMode() === "strict" ? t("settings.confirmEachStep") : t("mission.autoExecute");
    }
    switch (s.missionConfirmMode()) {
      case "key":
        return t("settings.reviewPlanFirst");
      case "strict":
        return t("settings.confirmEachStep");
      default:
        return t("mission.autoExecute");
    }
  };
  const cycleSupervision = () => {
    const next =
      s.missionConfirmMode() === "auto" ? "key" : s.missionConfirmMode() === "key" ? "strict" : "auto";
    void s.setMissionConfirmMode(next);
  };
  const cyclePipeline = () => {
    const order = PIPELINE_GUIDE.map((guide) => guide.id);
    const idx = order.indexOf(pipeline());
    pipeline.set(order[(idx + 1) % order.length]);
  };

  return (
    <View class="flex-row items-center flex-wrap gap-2 px-4 pt-2" style={{ width: "100%", maxWidth: 900, alignSelf: "center" }}>
      <SegmentedChoice
        options={[
          { value: "auto", label: t("chat.executionAuto") },
          { value: "single", label: t("chat.executionSingle") },
          { value: "team", label: t("chat.executionTeam") },
        ]}
        label={t("chat.executionMode")}
        testIDPrefix="execution"
        value={s.executionMode()}
        onChange={(mode) => {
          if (mode === "auto" || mode === "single" || mode === "team") s.executionMode.set(mode);
        }}
      />
      <If when={s.executionMode() === "team"}>
        <Button
          variant="outline"
          size="sm"
          icon="git-branch"
          label={t("common.modeLabel", { mode: pipelineLabel(pipeline()) })}
          testID="mission-pipeline-cycle"
          onPress={cyclePipeline}
          class="rounded-[7px] bg-surface text-[12px]"
        />
        <Button
          variant="outline"
          size="sm"
          icon="settings"
          label={t("mission.supervisionLabel", { mode: supervisionLabel() }) + " · " + autonomyShortLabel(autonomyForMode(s.missionConfirmMode()))}
          testID="mission-supervision-cycle"
          onPress={cycleSupervision}
          class="rounded-[7px] bg-surface text-[12px]"
        />
        <SwitchView identity={pipeline()} class="flex-1" style={{ minWidth: 150 }}>
          <Text testID="mission-pipeline-guide" class="text-[11.5px] text-muted-foreground ml-1">
            {pipelineGuide(pipeline()).summary}
          </Text>
        </SwitchView>
      </If>
    </View>
  );
}
