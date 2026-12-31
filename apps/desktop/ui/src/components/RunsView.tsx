import { EntryView } from "../ui/MotionView";
import { CARD_IN } from "../ui/motion";
import { computed, Text, View } from "nsh";
import { Button } from "../ui/shadcn";
import { COLOR_MOTION_CLASS } from "../ui/motion";
import type { AppState } from "../store";
import { missionStatusLabel, missionStatusTone, relativeTime, statusLabel, statusTone, strategyLabel } from "../ui/format";
import { NoticeBar, PageHeader, PageScroll, PageView } from "../ui/page";
import { Chip, IconBtn, StatusDot } from "../ui/primitives";
import { t } from "../i18n";

export function RunsView(props: { state: AppState }) {
  const s = props.state;
  const items = computed(s.unifiedTasks);
  return (
    <PageView>
      <PageHeader title={t("mission.runHistoryTitle")} sub={t("mission.taskCountTitle", { n: items().length })} />
      <NoticeBar message={() => s.notice()} />
      <PageScroll gap={10}>
        <If when={items().length === 0}>
          <EntryView preset={CARD_IN} class="items-center pt-16">
            <Text class="text-[15px] text-foreground" style={{ fontWeight: 600 }}>{t("mission.noTaskHistory")}</Text>
            <Text class="text-[13px] text-muted-foreground pt-1.5">{t("mission.emptyRecordsHint")}</Text>
          </EntryView>
        </If>
        <Each of={items()} key={(item) => item.kind + ":" + item.id}>
          {(item, index) => {
            const m = () => item().mission!;
            const task = () => item().chat!;
            return (
            <View class="flex-col">
            <If when={item().kind === "mission"}>
            <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col" testID={"runs-card-" + m().id}><Button variant="ghost"
              class={"h-auto w-full flex-row items-center justify-start gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3 text-left whitespace-normal active:scale-100 hover:border-border-strong hover:bg-surface-2 " + COLOR_MOTION_CLASS}
              role="button"
              accessibilityLabel={m().title}
              testID={"runs-mission-" + m().id}
              onPress={() => void s.openMission(m().id)}
            >
              <View class="flex-col gap-1 flex-1" style={{ minWidth: 0 }}>
                <Text class="text-[13px] text-foreground truncate" style={{ fontWeight: 550 }}>{m().title}</Text>
                <Text class="text-[11.5px] text-muted-foreground truncate">{m().objective}</Text>
              </View>
              <Chip label={t("common.team")} tone="accent" />
              <Chip label={missionStatusLabel(m())} tone={missionStatusTone(m())} />
              <Text class="text-[11.5px] text-muted-foreground">{relativeTime(m().updatedAt)}</Text>
            </Button></EntryView>
            </If>
            <If when={item().kind === "chat"}>
            <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} testID={"runs-card-" + task().id} class="flex-row items-start rounded-[10px] border border-border bg-surface transition duration-150 hover:border-border-strong hover:bg-surface-2">
              <Button variant="ghost"
                class={"h-auto flex-1 flex-col items-stretch justify-start gap-2 rounded-none bg-transparent px-3.5 py-3 text-left whitespace-normal active:scale-100 hover:bg-transparent " + COLOR_MOTION_CLASS}
                style={{ minWidth: 0 }}
                role="button"
                accessibilityLabel={task().title}
                testID={"runs-task-" + task().id}
                onPress={() => void s.loadRun(task().id)}
              >
                <View class="flex-row items-center gap-2">
                  <StatusDot status={item().status} />
                  <Text class="flex-1 text-[13px] text-foreground truncate" style={{ fontWeight: 550 }}>
                    {task().title}
                  </Text>
                  <Chip label={item().mission ? t("common.team") : strategyLabel(task().strategy)} tone="accent" />
                  <Chip label={item().mission?.attention ? missionStatusLabel(m()) : statusLabel(item().status)} tone={item().mission?.attention ? missionStatusTone(m()) : statusTone(item().status)} />
                </View>
                <View class="flex-row items-center gap-2">
                  <Text class="text-[11.5px] text-muted-foreground">{task().project}</Text>
                  <Text class="text-[11.5px] text-faint">·</Text>
                  <Text class="text-[11.5px] text-muted-foreground">{relativeTime(item().updatedAt)}</Text>
                  <If when={task().runCount > 1}>
                    <Text class="text-[11.5px] text-faint">·</Text>
                    <Text class="text-[11.5px] text-muted-foreground">{t("chat.dialogTurnCount", { n: task().runCount })}</Text>
                  </If>
                  <Text class="text-[11.5px] text-faint">·</Text>
                  <Text class="font-mono text-[11px] text-faint">{task().latestRunId.slice(0, 8)}</Text>
                </View>
              </Button>
              <View style={{ paddingTop: 10, paddingRight: 8, flexShrink: 0 }}>
                <IconBtn
                  variant="icon-danger"
                  name="trash-2"
                  label={t("mission.deleteTaskLabel", { title: task().title })}
                  size={14}
                  onPress={() => s.askDeleteTask(task())}
                  testID={"runs-delete-" + task().id}
                />
              </View>
            </EntryView>
            </If>
            </View>
            );
          }}
        </Each>
      </PageScroll>
    </PageView>
  );
}
