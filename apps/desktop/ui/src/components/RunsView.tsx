import { Text, View } from "nsh";
import type { AppState } from "../store";
import { relativeTime, statusLabel, statusTone, strategyLabel } from "../ui/format";
import { PageHeader, PageScroll, PageView } from "../ui/page";
import { Chip, StatusDot } from "../ui/primitives";

export function RunsView(props: { state: AppState }) {
  const s = props.state;
  return (
    <PageView>
      <PageHeader title="运行记录" sub={`${s.filteredRuns().length} 条`} />
      <PageScroll gap={10}>
        <If when={s.filteredRuns().length === 0}>
          <View class="items-center pt-16">
            <Text class="text-[15px] text-foreground" style={{ fontWeight: 600 }}>还没有运行记录</Text>
            <Text class="text-[13px] text-muted-foreground pt-1.5">回到对话页发送第一个任务，运行记录会出现在这里。</Text>
          </View>
        </If>
        <Each of={s.filteredRuns()} key={(r) => r.id}>
          {(run) => (
            <View
              class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3 transition duration-150 hover:border-border-strong hover:bg-surface-2 active:scale-[0.99]"
              role="button"
              accessibilityLabel={run().request}
              onPress={() => void s.loadRun(run().id)}
            >
              <View class="flex-row items-center gap-2">
                <StatusDot status={run().status} />
                <Text class="flex-1 text-[13px] text-foreground truncate" style={{ fontWeight: 550 }}>
                  {run().request}
                </Text>
                <Chip label={strategyLabel(run().strategy)} tone="accent" />
                <Chip label={statusLabel(run().status)} tone={statusTone(run().status)} />
              </View>
              <View class="flex-row items-center gap-2">
                <Text class="text-[11.5px] text-muted-foreground">{run().project}</Text>
                <Text class="text-[11.5px] text-faint">·</Text>
                <Text class="text-[11.5px] text-muted-foreground">{relativeTime(run().createdAt)}</Text>
                <Text class="text-[11.5px] text-faint">·</Text>
                <Text class="font-mono text-[11px] text-faint">{run().id.slice(0, 8)}</Text>
              </View>
            </View>
          )}
        </Each>
      </PageScroll>
    </PageView>
  );
}
