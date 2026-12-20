import { Scroll, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { TeamRunState } from "../../types";
import { statusLabel, statusTone } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { TeamSetup } from "./TeamSetup";
import { TeamRunView } from "./TeamRunView";

/** 团队页外壳：顶部操作栏、提示条，以及设置/运行两种状态。 */
export function TeamView(props: { state: AppState }) {
  const s = props.state;
  return (
    <View class="flex-1 flex-col bg-background" style={{ minWidth: 0, minHeight: 0 }}>
      <View class="flex-row items-center gap-2 border-b border-border bg-surface px-4" style={{ height: 44, flexShrink: 0 }}>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>团队</Text>
        <If when={s.teamRun() !== null}>
          <Chip label={`Team · ${(s.teamRun() as TeamRunState).tasks.length} 个任务`} tone="accent" />
          <Chip
            label={statusLabel((s.teamRun() as TeamRunState).status)}
            tone={statusTone((s.teamRun() as TeamRunState).status)}
          />
        </If>
        <If when={s.teamPlanning()}>
          <Chip label="正在规划" tone="accent" />
        </If>
        <View class="flex-1" />
        <If when={s.teamRun() !== null && !(s.teamRun() as TeamRunState).running}>
          <Btn variant="pill" onPress={() => s.resetTeamForm()} testID="team-new">
            <Icon name="plus" size={12} />
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>新团队任务</Text>
          </Btn>
        </If>
        <If when={s.teamRun() !== null && (s.teamRun() as TeamRunState).running}>
          <Btn variant="danger" onPress={() => void s.cancelTeam()} testID="team-stop">
            <Icon name="square" size={11} />
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>停止团队</Text>
          </Btn>
        </If>
      </View>

      <If when={s.notice() !== ""}>
        <View class="flex-row items-center gap-1.5 border-b border-border bg-surface-2 px-4 py-1.5">
          <View class="text-muted-foreground">
            <Icon name="circle-alert" size={12} />
          </View>
          <Text class="text-[11.5px] text-muted-foreground">{s.notice()}</Text>
        </View>
      </If>

      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        <View
          class="flex-col"
          style={{ width: "100%", maxWidth: 860, alignSelf: "center", paddingLeft: 16, paddingRight: 16, paddingTop: 20, paddingBottom: 24 }}
        >
          <If when={s.teamRun() !== null} else={<TeamSetup s={s} />}>
            <TeamRunView s={s} />
          </If>
        </View>
      </Scroll>
    </View>
  );
}
