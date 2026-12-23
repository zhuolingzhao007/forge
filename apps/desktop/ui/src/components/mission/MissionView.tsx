import { Text, View } from "nsh";
import type { AppState } from "../../store";
import type { MissionDetail } from "../../types";
import { pipelineLabel, statusLabel, statusTone } from "../../ui/format";
import { NoticeBar, PageHeader, PageView } from "../../ui/page";
import { Btn, Chip } from "../../ui/primitives";
import { MissionDetailView } from "./MissionDetailView";
import { MissionHome } from "./MissionHome";

export function MissionView(props: { state: AppState }) {
  const s = props.state;
  const detail = () => s.missionDetail();
  return (
    <PageView>
      <PageHeader>
        <If when={detail() !== null}>
          <Btn variant="pill" onPress={() => s.newMission()} testID="mission-back">
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>← 全部团队任务</Text>
          </Btn>
        </If>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
          {detail() ? (detail() as MissionDetail).title : "团队任务"}
        </Text>
        <If when={detail() !== null}>
          <Chip label={statusLabel((detail() as MissionDetail).status)} tone={statusTone((detail() as MissionDetail).status)} />
          <Chip label={pipelineLabel((detail() as MissionDetail).pipeline)} tone="accent" />
          <Chip label={`L${(detail() as MissionDetail).autonomy}`} />
        </If>
        <View class="flex-1" />
        <If when={detail() === null}>
          <Chip label={`${s.missions().length} 个任务`} />
        </If>
      </PageHeader>
      <NoticeBar message={() => s.notice()} />
      <If when={detail() !== null}>
        <MissionDetailView s={s} mission={detail() as MissionDetail} />
      </If>
      <If when={detail() === null}>
        <MissionHome s={s} />
      </If>
    </PageView>
  );
}
