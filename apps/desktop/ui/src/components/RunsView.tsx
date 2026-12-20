import { Scroll, Text, View } from "nsh";
import type { AppState } from "../store";
import { relativeTime, statusLabel, statusTone } from "../ui/format";
import { Chip, StatusDot } from "../ui/primitives";

function PageHead(props: { title: string; sub?: string }) {
  return (
    <View class="flex-row items-center gap-2 border-b border-border bg-surface px-4" style={{ height: 44, flexShrink: 0 }}>
      <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>{props.title}</Text>
      <If when={props.sub !== undefined && props.sub !== ""}>
        <Text class="text-[11.5px] text-muted-foreground">{props.sub || ""}</Text>
      </If>
    </View>
  );
}

export function RunsView(props: { state: AppState }) {
  const s = props.state;
  return (
    <View class="flex-1 flex-col bg-background" style={{ minWidth: 0, minHeight: 0 }}>
      <PageHead title="运行记录" sub={`${s.filteredRuns().length} 条`} />
      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        <View
          class="flex-col gap-2.5"
          style={{ width: "100%", maxWidth: 820, alignSelf: "center", paddingLeft: 16, paddingRight: 16, paddingTop: 20, paddingBottom: 24 }}
        >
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
                  <Chip label={run().strategy.charAt(0).toUpperCase() + run().strategy.slice(1)} tone="accent" />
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
        </View>
      </Scroll>
    </View>
  );
}
