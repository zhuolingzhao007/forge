import { Scroll, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState, NavPage } from "../store";
import { relativeTime, statusLabel, strategyLabel } from "../ui/format";
import { Btn, IconBtn, StatusDot } from "../ui/primitives";

type NavItem = { id: NavPage; label: string; icon: string };
const NAV_GROUPS: { label?: string; items: NavItem[] }[] = [
  {
    items: [
      { id: "chat", label: "对话", icon: "message-square" },
      { id: "runs", label: "任务", icon: "play" },
      { id: "team", label: "团队", icon: "git-branch" },
      { id: "verify", label: "验证", icon: "circle-check" },
      { id: "knowledge", label: "知识", icon: "book-open" },
    ],
  },
  {
    label: "工程",
    items: [
      { id: "fabric", label: "工作区", icon: "folder-open" },
      { id: "graph", label: "代码图", icon: "search" },
    ],
  },
  {
    label: "进化",
    items: [{ id: "evolution", label: "进化中心", icon: "refresh-cw" }],
  },
  {
    label: "实验室",
    items: [{ id: "lab", label: "实验发布", icon: "shield-check" }],
  },
];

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
        <Each of={NAV_GROUPS} key={(group) => group.label || "primary"}>
          {(group) => (
            <View class="flex-col gap-[1px]">
              <If when={!!group().label}>
                <Text class="text-faint uppercase tracking-[0.05em] px-[9px] pt-2 pb-0.5" style={{ fontSize: 10.5, fontWeight: 650 }}>
                  {group().label || ""}
                </Text>
              </If>
              <Each of={group().items} key={(item) => item.id}>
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
          )}
        </Each>
      </View>

      <View class="flex-row items-center justify-between px-[9px] pt-1.5 pb-0.5">
        <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 600 }}>最近任务</Text>
        <Text class="text-faint" style={{ fontSize: 11, fontWeight: 600 }}>{String(s.filteredTasks().length)}</Text>
      </View>

      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        <View class="flex-col gap-[2px]">
          <If when={s.filteredTasks().length === 0}>
            <Text class="text-[12px] text-muted-foreground p-2">还没有对话任务，发送一个任务开始使用。</Text>
          </If>
          <Each of={s.filteredTasks()} key={(t) => t.id}>
            {(task) => (
              <View
                class={
                  "flex-row items-start w-full rounded-[8px] border transition duration-150 " +
                  (s.selectedRun() === task().latestRunId
                    ? "bg-surface border-border"
                    : "border-transparent hover:bg-surface")
                }
              >
                <View
                  class="flex-1 flex-col gap-[2px] px-[9px] py-2 transition duration-150 active:scale-[0.98]"
                  style={{ minWidth: 0 }}
                  role="button"
                  accessibilityLabel={task().title}
                  onPress={() => void s.loadRun(task().id)}
                >
                  <View class="flex-row items-center gap-1.5">
                    <StatusDot status={task().status} />
                    <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                      {task().title}
                    </Text>
                  </View>
                  <Text class="text-[11.5px] text-muted-foreground pl-3 truncate">
                    {statusLabel(task().status)} · {strategyLabel(task().strategy)} · {task().runCount > 1 ? `${task().runCount} 轮 · ` : ""}{relativeTime(task().updatedAt)}
                  </Text>
                </View>
                <View style={{ paddingTop: 6, paddingRight: 4, flexShrink: 0 }}>
                  <IconBtn
                    variant="icon-danger"
                    name="trash-2"
                    label={`删除任务 ${task().title}`}
                    size={13}
                    onPress={() => s.askDeleteTask(task())}
                    testID={"task-delete-" + task().id}
                  />
                </View>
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
