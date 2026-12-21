import { Text, View } from "nsh";
import type { AppState } from "../store";
import { relativeTime, statusLabel, statusTone, strategyLabel } from "../ui/format";
import { NoticeBar, PageHeader, PageScroll, PageView } from "../ui/page";
import { Chip, IconBtn, StatusDot } from "../ui/primitives";

export function RunsView(props: { state: AppState }) {
  const s = props.state;
  return (
    <PageView>
      <PageHeader title="任务记录" sub={`${s.filteredTasks().length} 个任务`} />
      <NoticeBar message={() => s.notice()} />
      <PageScroll gap={10}>
        <If when={s.filteredTasks().length === 0}>
          <View class="items-center pt-16">
            <Text class="text-[15px] text-foreground" style={{ fontWeight: 600 }}>还没有任务记录</Text>
            <Text class="text-[13px] text-muted-foreground pt-1.5">回到对话页发送第一个任务，任务记录会出现在这里。</Text>
          </View>
        </If>
        <Each of={s.filteredTasks()} key={(t) => t.id}>
          {(task) => (
            <View class="flex-row items-start rounded-[10px] border border-border bg-surface transition duration-150 hover:border-border-strong hover:bg-surface-2">
              <View
                class="flex-1 flex-col gap-2 px-3.5 py-3 transition duration-150 active:scale-[0.99]"
                style={{ minWidth: 0 }}
                role="button"
                accessibilityLabel={task().title}
                onPress={() => void s.loadRun(task().id)}
              >
                <View class="flex-row items-center gap-2">
                  <StatusDot status={task().status} />
                  <Text class="flex-1 text-[13px] text-foreground truncate" style={{ fontWeight: 550 }}>
                    {task().title}
                  </Text>
                  <Chip label={strategyLabel(task().strategy)} tone="accent" />
                  <Chip label={statusLabel(task().status)} tone={statusTone(task().status)} />
                </View>
                <View class="flex-row items-center gap-2">
                  <Text class="text-[11.5px] text-muted-foreground">{task().project}</Text>
                  <Text class="text-[11.5px] text-faint">·</Text>
                  <Text class="text-[11.5px] text-muted-foreground">{relativeTime(task().updatedAt)}</Text>
                  <If when={task().runCount > 1}>
                    <Text class="text-[11.5px] text-faint">·</Text>
                    <Text class="text-[11.5px] text-muted-foreground">{task().runCount} 轮对话</Text>
                  </If>
                  <Text class="text-[11.5px] text-faint">·</Text>
                  <Text class="font-mono text-[11px] text-faint">{task().latestRunId.slice(0, 8)}</Text>
                </View>
              </View>
              <View style={{ paddingTop: 10, paddingRight: 8, flexShrink: 0 }}>
                <IconBtn
                  variant="icon-danger"
                  name="trash-2"
                  label={`删除任务 ${task().title}`}
                  size={14}
                  onPress={() => s.askDeleteTask(task())}
                  testID={"runs-delete-" + task().id}
                />
              </View>
            </View>
          )}
        </Each>
      </PageScroll>
    </PageView>
  );
}
