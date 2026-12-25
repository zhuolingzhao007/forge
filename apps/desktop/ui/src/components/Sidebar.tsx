import { keymap, Scroll, signal, Text, token, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState, NavPage } from "../store";
import { pipelineLabel, relativeTime, statusLabel } from "../ui/format";
import { Btn, Chip, IconBtn, StatusDot } from "../ui/primitives";

type NavItem = { id: NavPage; label: string; icon: string };
const NAV_GROUPS: { label?: string; items: NavItem[] }[] = [
  {
    items: [
      { id: "chat", label: "对话", icon: "message-square" },
      { id: "team", label: "团队", icon: "users" },
    ],
  },
  {
    label: "工程",
    items: [
      { id: "git", label: "Git", icon: "git-branch" },
      { id: "verify", label: "验证", icon: "circle-check" },
      { id: "graph", label: "代码图", icon: "search" },
    ],
  },
];

function settingsShortcutLabel(): string {
  try {
    return keymap.label("mod+,") || "⌘,";
  } catch {
    return "⌘,";
  }
}

export function Sidebar(props: { state: AppState }) {
  const s = props.state;
  const query = signal("");
  const visibleTasks = () => {
    const q = query().trim().toLowerCase();
    const list = s.unifiedTasks();
    if (!q) return list;
    return list.filter((t) => t.title.toLowerCase().includes(q) || (t.project || "").toLowerCase().includes(q));
  };
  const alertOf = (id: string) => s.taskAlerts()[id];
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
      <Btn variant="primary" class="w-full" onPress={() => s.newTask()} testID="new-task">
        <Icon name="plus" size={14} />
        <Text class="text-[13px] text-primary-foreground" style={{ fontWeight: 550 }}>新任务</Text>
      </Btn>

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

      <View class="flex-row items-center justify-between px-[9px] pt-1.5 pb-0.5 gap-2">
        <View class="flex-row items-center gap-1.5 flex-1" style={{ minWidth: 0 }}>
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 600 }}>最近任务</Text>
          <Text class="text-faint" style={{ fontSize: 11, fontWeight: 600 }}>{String(visibleTasks().length)}</Text>
        </View>
        <Btn
          variant="pill"
          active={s.nav() === "runs"}
          style={{ height: 22, paddingLeft: 8, paddingRight: 8 }}
          onPress={() => s.selectNav("runs")}
          accessibilityLabel="查看全部任务记录"
          testID="runs-open-all"
        >
          <Text class="text-[11px] text-muted-foreground">全部</Text>
        </Btn>
      </View>

      <View class="px-1.5 pb-1">
        <Input
          value={query()}
          onChange={(e) => query.set(e.value)}
          placeholder="搜索任务…"
          accessibilityLabel="搜索任务"
          testID="task-search"
          class="rounded-[7px] border border-border bg-surface px-2 text-[12px] text-foreground placeholder:text-faint"
          style={{ height: 28 }}
        />
      </View>

      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        <View class="flex-col gap-[2px]">
          <If when={visibleTasks().length === 0}>
            <Text class="text-[12px] text-muted-foreground p-2">
              {query().trim() !== "" ? "没有匹配的任务。" : "还没有对话任务，发送一个任务开始使用。"}
            </Text>
          </If>
          <Each of={visibleTasks()} key={(u) => u.kind + ":" + u.id}>
            {(u) => (
              <View class="flex-col">
              <If when={u().kind === "mission"}>
                <View class="flex-row items-start w-full rounded-[8px] border transition duration-150 border-transparent hover:bg-surface">
                  <View
                    class="flex-1 flex-col gap-[2px] px-[9px] py-2 transition duration-150 active:scale-[0.98]"
                    style={{ minWidth: 0 }}
                    role="button"
                    accessibilityLabel={u().title}
                    testID={"mission-nav-" + u().id}
                    onPress={() => void s.openMission(u().id)}
                  >
                    <View class="flex-row items-center gap-1.5">
                      <Chip label="团队" tone="accent" />
                      <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>{u().title}</Text>
                    </View>
                    <Text class="text-[11.5px] text-muted-foreground truncate">
                      {u().mission ? pipelineLabel(u().mission!.pipeline) : "团队"} · {statusLabel(u().status)} · {relativeTime(u().updatedAt)}
                    </Text>
                  </View>
                  <View style={{ paddingTop: 6, paddingRight: 4, flexShrink: 0 }}>
                    <IconBtn
                      variant="icon-danger"
                      name="trash-2"
                      label={`删除团队任务 ${u().title}`}
                      size={13}
                      onPress={() => s.askDeleteMission(u().mission ? { id: u().id, title: u().title, status: u().status, objective: u().mission?.objective || u().title } : { id: u().id, title: u().title, status: u().status })}
                      testID={"mission-delete-" + u().id}
                    />
                  </View>
                </View>
              </If>
              <If when={u().kind === "chat"}>
                <View
                  class={
                    "flex-row items-start w-full rounded-[8px] border transition duration-150 " +
                    (s.selectedRun() === u().chat?.latestRunId ? "bg-surface border-border" : "border-transparent hover:bg-surface")
                  }
                >
                  <View
                    class="flex-1 flex-col gap-[2px] px-[9px] py-2 transition duration-150 active:scale-[0.98]"
                    style={{ minWidth: 0 }}
                    role="button"
                    accessibilityLabel={u().title}
                    testID={"task-open-" + u().id}
                    onPress={() => void s.loadRun(u().id)}
                  >
                    <View class="flex-row items-center gap-1.5">
                      <StatusDot status={u().status} />
                      <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>{u().title}</Text>
                      <If when={!!alertOf(u().id)}>
                        <Chip
                          label={alertOf(u().id) === "needs_input" ? "待确认" : alertOf(u().id) === "failed" ? "失败" : "完成"}
                          tone={alertOf(u().id) === "needs_input" ? "warning" : alertOf(u().id) === "failed" ? "danger" : "success"}
                        />
                      </If>
                    </View>
                    <Text class="text-[11.5px] text-muted-foreground truncate" style={{ paddingLeft: 13, color: token("muted-foreground") }}>
                      {`${u().project} · ${statusLabel(u().status)}${(u().chat?.runCount || 1) > 1 ? ` · ${u().chat!.runCount} 轮` : ""} · ${relativeTime(u().updatedAt)}`}
                    </Text>
                  </View>
                  <View style={{ paddingTop: 6, paddingRight: 4, flexShrink: 0 }}>
                    <IconBtn
                      variant="icon-danger"
                      name="trash-2"
                      label={`删除任务 ${u().title}`}
                      size={13}
                      onPress={() => s.askDeleteTask(u().chat!)}
                      testID={"task-delete-" + u().id}
                    />
                  </View>
                </View>
              </If>
              </View>
            )}
          </Each>
        </View>
      </Scroll>

      <View class="border-t border-border pt-2 flex-row items-center gap-1.5">
        <Btn variant="nav" class="flex-1 justify-start" onPress={() => s.openSettings()} testID="sidebar-settings" accessibilityLabel="打开设置">
          <Icon name="settings" size={15} />
          <Text class="text-[13px] flex-1">设置</Text>
          <Text class="text-[11px] text-faint">{settingsShortcutLabel()}</Text>
        </Btn>
        <Btn variant="pill" onPress={() => s.openSettings("mcp")} testID="sidebar-mcp" accessibilityLabel="MCP 服务器配置" style={{ height: 30 }}>
          <Icon name="terminal" size={13} />
          <Text class="text-[12px] text-foreground">MCP</Text>
        </Btn>
      </View>
    </View>
  );
}
