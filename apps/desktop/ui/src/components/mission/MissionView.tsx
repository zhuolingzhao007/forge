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
import { MissionHome } from "./MissionHome";
import { SwitchView } from "../../ui/MotionView";
import { NAV_IN } from "../../ui/motion";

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
          <Breadcrumb>
            <BreadcrumbList class="flex-row items-center gap-1.5">
              <BreadcrumbItem>
                <BreadcrumbLink
                  label="全部团队"
                  onPress={() => {
                    diagOpen.set(false);
                    s.newMission();
                  }}
                  testID="mission-back"
                  class="text-[12px] text-muted-foreground hover:text-foreground"
                />
              </BreadcrumbItem>
              <BreadcrumbSeparator class="text-faint" />
              <BreadcrumbItem>
                <BreadcrumbPage label={shortTitle(detail()!)} class="text-[12.5px] text-foreground max-w-[420px]" />
              </BreadcrumbItem>
            </BreadcrumbList>
          </Breadcrumb>
          <Badge variant="outline" label={pipelineLabel((detail() as MissionDetail).pipeline)} class="rounded-[5px]" />
          <View class="flex-1" />

          <If when={detail()!.status === "running"}>
            <Button
              variant="outline"
              size="sm"
              onPress={() => void s.pauseMission()}
              testID="mission-pause"
              class="rounded-[7px]"
            >
              <Text class="text-[12px] text-foreground">暂停</Text>
            </Button>
          </If>
          <If when={detail()!.status === "paused" || detail()!.status === "cancelled"}>
            <Button
              variant="default"
              size="sm"
              onPress={() => void s.resumeMission()}
              testID="mission-resume"
              class="rounded-[7px]"
            >
              <Text class="text-[12px] text-primary-foreground">继续</Text>
            </Button>
          </If>
          <If when={detail()!.status === "draft"}>
            <Button
              variant="default"
              size="sm"
              onPress={() => void s.startMission()}
              testID="mission-start"
              class="rounded-[7px]"
            >
              <Text class="text-[12px] text-primary-foreground">启动执行</Text>
            </Button>
          </If>
          <If when={detail()!.status === "running" || detail()!.status === "paused"}>
            <Button
              variant="ghost"
              size="sm"
              onPress={() => void s.cancelMission()}
              testID="mission-cancel"
              class="rounded-[7px] text-danger hover:bg-danger-weak"
            >
              <Text class="text-[12px] text-danger">停止</Text>
            </Button>
          </If>
          <Button
            variant="ghost"
            size="sm"
            accessibilityLabel="删除团队任务"
            testID="mission-delete-header"
            onPress={() => void s.askDeleteMission(detail()!)}
            class="rounded-[7px] text-danger hover:bg-danger-weak px-2"
          >
            <Text class="text-[12px] text-danger">删除</Text>
          </Button>
          <Button
            variant={diagOpen() ? "secondary" : "ghost"}
            size="icon-sm"
            accessibilityLabel="详情与诊断"
            testID="mission-diagnostics"
            onPress={() => diagOpen.update((v) => !v)}
            class="rounded-[7px] text-muted-foreground"
          >
            <Icon name="sliders-horizontal" size={14} />
          </Button>
        </If>
        <If when={detail() === null}>
          <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>团队任务</Text>
          <View class="flex-1" />
        </If>
      </View>

      <SwitchView identity={detail()?.id || (s.selectedMissionId() ? "loading" : "home")} preset={NAV_IN} class="flex-1 flex-col" style={{ minHeight: 0 }} testID="mission-page-motion">
      <If when={detail() !== null}>
        <MissionDetailView
          s={s}
          mission={detail() as MissionDetail}
          diagnosticsOpen={diagOpen()}
          onCloseDiagnostics={() => diagOpen.set(false)}
        />
      </If>
      <If when={detail() === null && s.selectedMissionId() !== null}>
        <Text class="text-[12px] text-muted-foreground p-3">正在读取团队任务…</Text>
      </If>
      <If when={s.selectedMissionId() === null}>
        <MissionHome s={s} />
      </If>
      </SwitchView>
    </View>
  );
}

function shortTitle(m: MissionDetail): string {
  const raw = (m.title || m.objective || "团队任务").trim();
  return raw.length > 42 ? raw.slice(0, 42) + "…" : raw;
}
