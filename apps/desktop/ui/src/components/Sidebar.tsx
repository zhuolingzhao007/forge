import { Scroll, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState, NavPage } from "../store";
import { relativeTime, statusLabel } from "../ui/format";
import { Btn, StatusDot } from "../ui/primitives";

const NAV_ITEMS: { id: NavPage; label: string; icon: string }[] = [
  { id: "chat", label: "对话", icon: "message-square" },
  { id: "runs", label: "运行", icon: "play" },
  { id: "team", label: "团队", icon: "git-branch" },
  { id: "verify", label: "验证", icon: "circle-check" },
  { id: "knowledge", label: "知识", icon: "book-open" },
];

function strategyLabel(strategy: string): string {
  if (!strategy) return "";
  return strategy.charAt(0).toUpperCase() + strategy.slice(1);
}

export function Sidebar(props: { state: AppState }) {
  const s = props.state;
  return (
    <View
      class="flex-col border-r border-border bg-surface-2 w-[248px] max-[1100px]:w-[210px]"
      style={{
        flexShrink: 0,
        minHeight: 0,
        paddingTop: 10,
        paddingBottom: 10,
        paddingLeft: 8,
        paddingRight: 8,
        gap: 8,
      }}
    >
      <View class="flex-col gap-[1px]">
        <Each of={NAV_ITEMS} key={(item) => item.id}>
          {(item) => (
            <Btn
              variant="nav"
              active={s.nav() === item().id}
              onPress={() => s.selectNav(item().id)}
              class="w-full justify-start"
              testID={"nav-" + item().id}
            >
              <Icon name={item().icon} size={15} />
              <Text class="text-[13px]" style={{ fontWeight: s.nav() === item().id ? 550 : 400 }}>
                {item().label}
              </Text>
            </Btn>
          )}
        </Each>
      </View>

      <View class="flex-row items-center justify-between px-[9px] pt-1.5 pb-0.5">
        <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 600 }}>最近运行</Text>
        <Text class="text-faint" style={{ fontSize: 11, fontWeight: 600 }}>{String(s.filteredRuns().length)}</Text>
      </View>

      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        <View class="flex-col gap-[1px]">
          <If when={s.filteredRuns().length === 0}>
            <Text class="text-[12px] text-muted-foreground p-2">还没有运行记录，发送一个任务开始使用。</Text>
          </If>
          <Each of={s.filteredRuns()} key={(r) => r.id}>
            {(run) => (
              <View
                class={
                  "flex-col gap-[2px] w-full rounded-[8px] px-[9px] py-2 transition duration-150 active:scale-[0.98] " +
                  (s.selectedRun() === run().id
                    ? "bg-surface border border-border"
                    : "border border-transparent hover:bg-surface")
                }
                role="button"
                accessibilityLabel={run().request}
                onPress={() => void s.loadRun(run().id)}
              >
                <View class="flex-row items-center gap-1.5">
                  <StatusDot status={run().status} />
                  <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                    {run().request}
                  </Text>
                </View>
                <Text class="text-[11.5px] text-muted-foreground pl-3 truncate">
                  {statusLabel(run().status)} · {strategyLabel(run().strategy)} · {relativeTime(run().createdAt)}
                </Text>
              </View>
            )}
          </Each>
        </View>
      </Scroll>

      <View class="border-t border-border pt-2">
        <Btn variant="nav" class="w-full justify-start" onPress={() => s.newTask()} testID="new-task">
          <Icon name="plus" size={15} />
          <Text class="text-[13px]">新任务</Text>
        </Btn>
      </View>
    </View>
  );
}
