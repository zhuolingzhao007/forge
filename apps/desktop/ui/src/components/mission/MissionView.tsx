import { signal, Text, View } from "nsh";
import type { AppState } from "../../store";
import type { MissionDetail } from "../../types";
import { confirmModeOf, type ConfirmMode } from "../../lib/timeline";
import { pipelineLabel } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { MissionDetailView } from "./MissionDetailView";
import { MissionHome } from "./MissionHome";
import { ConfirmModePopover } from "../timeline/ConfirmModePopover";

export function MissionView(props: { state: AppState }) {
  const s = props.state;
  const detail = () => s.missionDetail();
  const diagOpen = signal(false);
  const mode = () => detail() ? confirmModeOf(detail(), s.missionConfirmMode()) : s.missionConfirmMode();
  const changeMode = (m: ConfirmMode) => {
    void s.setMissionConfirmMode(m);
  };

  return (
    <View class="flex-1 flex-col bg-background" style={{ minWidth: 0, minHeight: 0 }}>
      <View class="flex-row items-center gap-2 border-b border-border bg-surface px-4" style={{ height: 46, flexShrink: 0 }}>
        <If when={detail() !== null}>
          <Btn variant="pill" onPress={() => { diagOpen.set(false); s.newMission(); }} testID="mission-back" style={{ height: 28 }}>
            <Text class="text-[12px] text-foreground">‹ 全部团队</Text>
          </Btn>
        </If>
        <Text class="text-[13px] text-foreground truncate" style={{ fontWeight: 600, maxWidth: 520 }}>
          {detail() ? shortTitle(detail()!) : "团队任务"}
        </Text>
        <If when={detail() !== null}>
          <Chip label={pipelineLabel((detail() as MissionDetail).pipeline)} tone="accent" />
          <View class="flex-1" />
          <ConfirmModePopover
            value={mode}
            onChange={changeMode}
            testID="mission-header-confirm-mode"
          />
          <If when={detail()!.status === "running"}>
            <Btn variant="pill" onPress={() => void s.pauseMission()} testID="mission-pause" style={{ height: 28 }}>
              <Text class="text-[12px] text-foreground">暂停</Text>
            </Btn>
          </If>
          <If when={detail()!.status === "paused" || detail()!.status === "cancelled"}>
            <Btn variant="primary" onPress={() => void s.resumeMission()} testID="mission-resume" style={{ height: 28 }}>
              <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>继续</Text>
            </Btn>
          </If>
          <If when={detail()!.status === "draft"}>
            <Btn variant="primary" onPress={() => void s.startMission()} testID="mission-start" style={{ height: 28 }}>
              <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>启动执行</Text>
            </Btn>
          </If>

          <If when={detail()!.status === "running" || detail()!.status === "paused"}>
            <Btn variant="pill" onPress={() => void s.cancelMission()} testID="mission-cancel" style={{ height: 28 }}>
              <Text class="text-[12px] text-danger">停止</Text>
            </Btn>
          </If>
          <If when={detail()!.status !== "running"}>
            <Btn
              variant="icon"
              accessibilityLabel="删除团队任务"
              testID="mission-delete-header"
              onPress={() => void s.askDeleteMission(detail()!)}
            >
              <Text class="text-[13px] text-danger">删除</Text>
            </Btn>
          </If>
          <Btn
            variant="icon"
            accessibilityLabel="详情与诊断"
            testID="mission-diagnostics"
            onPress={() => diagOpen.update((v) => !v)}
          >
            <Text class="text-[14px] text-muted-foreground">⚙</Text>
          </Btn>
        </If>
        <If when={detail() === null}>
          <View class="flex-1" />
          <Chip label={`${s.missions().length} 个任务`} />
        </If>
      </View>

      <If when={detail() !== null}>
        <MissionDetailView
          s={s}
          mission={detail() as MissionDetail}
          diagnosticsOpen={diagOpen()}
          onCloseDiagnostics={() => diagOpen.set(false)}
        />
      </If>
      <If when={detail() === null}>
        <MissionHome s={s} />
      </If>
    </View>
  );
}

function shortTitle(m: MissionDetail): string {
  const raw = (m.title || m.objective || "团队任务").trim();
  return raw.length > 42 ? raw.slice(0, 42) + "…" : raw;
}
