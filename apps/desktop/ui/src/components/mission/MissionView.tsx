import { Text, View, signal } from "nsh";
import { Button } from "../../ui/shadcn";
import type { AppState } from "../../store";
import type { MissionDetail } from "../../types";
import { pipelineLabel } from "../../ui/format";
import { MissionDetailView } from "./MissionDetailView";
import { PageHeader, PageView } from "../../ui/page";
import { Chip, IconBtn } from "../../ui/primitives";
import { SwitchView } from "../../ui/MotionView";
import { NAV_IN } from "../../ui/motion";
import { t } from "../../i18n";

export function MissionView(props: { state: AppState }) {
  const s = props.state;
  const detail = () => s.missionDetail();
  const diagOpen = signal(false);

  return (
    <PageView>
      <PageHeader>
        <If when={detail() !== null}>
          <Button
            variant="ghost"
            size="sm"
            icon="chevron-left"
            label={t("mission.runHistoryTitle")}
            onPress={() => {
              diagOpen.set(false);
              s.selectNav("runs");
            }}
            testID="mission-back"
            accessibilityLabel={t("mission.runHistoryTitle")}
            class="rounded-md px-2 gap-1 text-muted-foreground hover:text-foreground hover:bg-surface-2"
          />
          <View class="h-4 w-px bg-border shrink-0" />
          <Text class="text-sm text-foreground flex-1 truncate font-semibold">
            {(detail()!.title || detail()!.objective || t("mission.teamTask")).trim()}
          </Text>
          <Chip label={pipelineLabel((detail() as MissionDetail).pipeline)} tone="default" />
          <MissionControls s={s} mission={detail()!} />
          <IconBtn
            name="trash-2"
            label={t("mission.deleteTeamTask")}
            variant="icon-danger"
            testID="mission-delete-header"
            onPress={() => void s.askDeleteMission(detail()!)}
          />
          <IconBtn
            name="sliders-horizontal"
            label={t("common.detailsDiagnostics")}
            testID="mission-diagnostics"
            onPress={() => diagOpen.update((v) => !v)}
          />
        </If>
        <If when={detail() === null}>
          <Text class="text-sm text-foreground flex-1 font-semibold">{t("mission.teamTask")}</Text>
        </If>
      </PageHeader>

      <SwitchView identity={detail()?.id || "loading"} preset={NAV_IN} class="flex-1 flex-col" style={{ minHeight: 0 }} testID="mission-page-motion">
      <If when={detail() !== null}>
        <MissionDetailView
          s={s}
          mission={detail() as MissionDetail}
          diagnosticsOpen={diagOpen()}
          onCloseDiagnostics={() => diagOpen.set(false)}
        />
      </If>
      <If when={detail() === null && s.selectedMissionId() !== null}>
        <Text class="text-[12px] text-muted-foreground p-3">{t("mission.loadingTeamTask")}</Text>
      </If>
      </SwitchView>
    </PageView>
  );
}

export function MissionControls(props: { s: Pick<AppState, "pauseMission" | "resumeMission" | "startMission" | "cancelMission">; mission: MissionDetail }) {
  const s = props.s;
  return (
    <View class="flex-row items-center gap-2">
      <If when={props.mission.status === "running"}>
        <Button
          variant="outline"
          size="sm"
          onPress={() => void s.pauseMission()}
          testID="mission-pause"
          class="rounded-[7px]"
        >
          <Text class="text-[12px] text-foreground">{t("action.pause")}</Text>
        </Button>
      </If>
      <If when={props.mission.status === "paused" || (!props.mission.runId && props.mission.status === "cancelled")}>
        <Button
          variant="default"
          size="sm"
          onPress={() => void s.resumeMission()}
          testID="mission-resume"
          class="rounded-[7px]"
        >
          <Text class="text-[12px] text-primary-foreground">{t("action.continue")}</Text>
        </Button>
      </If>
      <If when={props.mission.status === "draft"}>
        <Button
          variant="default"
          size="sm"
          onPress={() => void s.startMission()}
          testID="mission-start"
          class="rounded-[7px]"
        >
          <Text class="text-[12px] text-primary-foreground">{t("action.startExecution")}</Text>
        </Button>
      </If>
      <If when={props.mission.status === "running" || props.mission.status === "paused"}>
        <Button
          variant="ghost"
          size="sm"
          onPress={() => void s.cancelMission()}
          testID="mission-cancel"
          class="rounded-[7px] text-danger hover:bg-danger-weak"
        >
          <Text class="text-[12px] text-danger">{t("action.stop")}</Text>
        </Button>
      </If>
    </View>
  );
}
