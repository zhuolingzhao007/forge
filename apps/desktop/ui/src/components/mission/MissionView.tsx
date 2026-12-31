import { Text, View, signal } from "nsh";
import {
  Badge,
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
  Button,
} from "../../ui/shadcn";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { MissionDetail } from "../../types";
import { pipelineLabel } from "../../ui/format";
import { MissionDetailView } from "./MissionDetailView";
import { SwitchView } from "../../ui/MotionView";
import { NAV_IN } from "../../ui/motion";
import { t } from "../../i18n";

export function MissionView(props: { state: AppState }) {
  const s = props.state;
  const detail = () => s.missionDetail();
  const diagOpen = signal(false);

  return (
    <View class="flex-1 flex-col bg-background" style={{ minWidth: 0, minHeight: 0 }}>
      <View
        class="flex-row items-center gap-3 border-b border-border bg-surface px-4"
        style={{ height: 48, flexShrink: 0 }}
      >
        <If when={detail() !== null}>
          <Breadcrumb class="flex-1 min-w-0">
            <BreadcrumbList class="flex-row items-center gap-1.5 flex-1 min-w-0">
              <BreadcrumbItem>
                <BreadcrumbLink
                  label={t("mission.runHistoryTitle")}
                  onPress={() => {
                    diagOpen.set(false);
                    s.selectNav("runs");
                  }}
                  testID="mission-back"
                  class="text-[12px] text-muted-foreground hover:text-foreground"
                />
              </BreadcrumbItem>
              <BreadcrumbSeparator class="text-faint" />
              <BreadcrumbItem>
                <BreadcrumbPage label={(detail()!.title || detail()!.objective || t("mission.teamTask")).trim()} class="text-[12.5px] text-foreground truncate max-w-[560px]" />
              </BreadcrumbItem>
            </BreadcrumbList>
          </Breadcrumb>
          <Badge variant="outline" label={pipelineLabel((detail() as MissionDetail).pipeline)} class="rounded-[5px]" />
          <View class="flex-1" />

          <MissionControls s={s} mission={detail()!} />
          <Button
            variant="ghost"
            size="sm"
            accessibilityLabel={t("mission.deleteTeamTask")}
            testID="mission-delete-header"
            onPress={() => void s.askDeleteMission(detail()!)}
            class="rounded-[7px] text-danger hover:bg-danger-weak px-2"
          >
            <Text class="text-[12px] text-danger">{t("action.delete")}</Text>
          </Button>
          <Button
            variant={diagOpen() ? "secondary" : "ghost"}
            size="icon-sm"
            accessibilityLabel={t("common.detailsDiagnostics")}
            testID="mission-diagnostics"
            onPress={() => diagOpen.update((v) => !v)}
            class="rounded-[7px] text-muted-foreground"
          >
            <Icon name="sliders-horizontal" size={14} />
          </Button>
        </If>
        <If when={detail() === null}>
          <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>{t("mission.teamTask")}</Text>
          <View class="flex-1" />
        </If>
      </View>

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
    </View>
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
