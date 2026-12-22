import { Scroll, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { TeamRunState } from "../../types";
import { statusLabel, statusTone } from "../../ui/format";
import { NoticeBar, PageContent, PageHeader, PageScroll, PageView } from "../../ui/page";
import { Btn, Chip, IconBtn } from "../../ui/primitives";
import { TeamComposer } from "./TeamComposer";
import { TeamSetup } from "./TeamSetup";
import { TeamRunView } from "./TeamRunView";

/** 团队页外壳：顶部操作栏、提示条，以及设置/运行两种状态。 */
export function TeamView(props: { state: AppState }) {
  const s = props.state;
  return (
    <PageView>
      <PageHeader>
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
        <IconBtn
          name="panel-right"
          label="收起/展开右侧面板"
          size={15}
          onPress={() => s.toggleRightPanel("team")}
          testID="toggle-right-panel-team"
        />
      </PageHeader>

      <NoticeBar message={() => s.notice()} />

      <If when={s.teamRun() === null && s.activeTeamRun() !== null}>
        <View class="flex-row items-center gap-2 border-b border-border bg-accent-weak px-4 py-2">
          <View class="text-accent">
            <Icon name="git-branch" size={13} />
          </View>
          <Text class="text-[12px] text-foreground flex-1 truncate">
            团队任务在后台执行中（{(s.activeTeamRun() as TeamRunState).tasks.length} 个任务 · {statusLabel((s.activeTeamRun() as TeamRunState).status)}）
          </Text>
          <Btn variant="pill" onPress={() => void s.openActiveTeam()} testID="team-open-active">
            <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>查看进度</Text>
          </Btn>
        </View>
      </If>

      <If
        when={s.teamRun() !== null}
        else={
          <View class="flex-1 flex-col" style={{ minHeight: 0 }}>
            <Scroll class="flex-1" style={{ minHeight: 0 }}>
              <PageContent maxWidth={860} gap={12}>
                <TeamSetup s={s} />
              </PageContent>
            </Scroll>
            <TeamComposer s={s} />
          </View>
        }
      >
        <PageScroll maxWidth={860} gap={0}>
          <TeamRunView s={s} />
        </PageScroll>
      </If>
    </PageView>
  );
}
