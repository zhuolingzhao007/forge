import { computed, keymap, Scroll, signal, Text, token, View } from "nsh";
import {
  Button,
  Sidebar as ShSidebar,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuAction,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarSeparator,
} from "../ui/shadcn";
import { Input } from "../ui/input";
import { Icon } from "ui-native";
import { visibleNavGroups, type NavItem } from "../lib/navigation";
import { defaultGroupExpanded, groupUnifiedTasksByProject, type ProjectTaskGroup } from "../lib/tasks";
import type { AppState } from "../store";
import { missionStatusLabel, pipelineLabel, relativeTime, statusLabel } from "../ui/format";
import { COLOR_MOTION_CLASS, GLYPH_IN } from "../ui/motion";
import { SwitchView } from "../ui/MotionView";
import { Disclosure } from "../ui/Disclosure";
import { AgentLanesSection } from "./sidebar/AgentLanesSection";
import { t } from "../i18n";

export function Sidebar(props: { state: AppState }) {
  const s = props.state;
  const query = signal("");
  const expandedOverride = signal<Record<string, boolean>>({});
  const searching = () => query().trim() !== "";
  const visibleTasks = () => {
    const q = query().trim().toLowerCase();
    const list = s.unifiedTasks();
    if (!q) return list;
    const names = new Map(s.projects().map((p) => [p.id, p.name]));
    return list.filter((task) => {
      const projectName = names.get(task.projectId) || task.project || "";
      return task.title.toLowerCase().includes(q) || projectName.toLowerCase().includes(q);
    });
  };
  const groups = computed(() => groupUnifiedTasksByProject(visibleTasks(), s.projects(), s.project()?.id ?? null));
  const isExpanded = (group: ProjectTaskGroup) => {
    const override = expandedOverride()[group.projectId];
    if (override !== undefined) return override;
    return defaultGroupExpanded(group, s.project() !== null, searching());
  };
  const toggleGroup = (group: ProjectTaskGroup) => {
    expandedOverride.set({ ...expandedOverride(), [group.projectId]: !isExpanded(group) });
  };
  const alertOf = (id: string) => s.taskAlerts()[id];
  const dotColor = (status: string) => {
    if (status === "completed") return token("success");
    if (status === "failed") return token("danger");
    if (["executing", "running", "verifying", "exploring"].includes(status)) return token("primary");
    if (["paused", "recovering", "waiting_approval", "created"].includes(status)) return token("warning");
    return token("faint");
  };

  return (
    <ShSidebar variant="sidebar" collapsible="none" class="bg-surface border-r border-border" style={{ width: 232, flexShrink: 0, minHeight: 0 }}>
      <SidebarHeader class="gap-3 px-3 pt-3 pb-1.5">
        <Button
          variant="default"
          size="sm"
          accessibilityLabel={t("action.newTask")}
          testID="new-task"
          onPress={() => s.newTask()}
          class="w-full justify-start rounded-[8px] px-3 font-medium"
        >
          <Icon name="square-pen" size={14} />
          <Text class="text-[12.5px] text-primary-foreground flex-1 text-left ml-2" style={{ fontWeight: 550 }}>{t("action.newTask")}</Text>
        </Button>
      </SidebarHeader>

      <View class="flex-1 flex-col" style={{ minHeight: 0, overflow: "hidden" }}>
        <View class="shrink-0 flex-col">
        <Each of={visibleNavGroups(s.settings().scope)} key={(g) => g.label}>
          {(group) => (
            <SidebarGroup class="py-1 px-2">
              <SidebarGroupLabel label={t(group().label)} class="px-2 text-[11px] text-faint" />
              <SidebarGroupContent>
                <SidebarMenu class="gap-[2px]">
                  <Each<NavItem> of={group().items} key={(item) => item.id}>
                    {(item) => (
                      <SidebarMenuItem class="relative">
                        <View class={"absolute left-0 top-[7px] h-[16px] w-[3px] rounded-full bg-accent transition duration-[240ms] motion-reduce:transition-none " + (s.nav() === item().id ? "scale-y-100 translate-x-0" : "scale-y-0 -translate-x-1")} style={{ pointerEvents: "none", zIndex: 1 }} />
                        <SidebarMenuButton
                          label={t(item().label)}
                          icon={item().icon}
                          isActive={s.nav() === item().id}
                          onPress={() => s.selectNav(item().id)}
                          accessibilityLabel={t(item().label)}
                          testID={"nav-" + item().id}
                        />
                      </SidebarMenuItem>
                    )}
                  </Each>
                </SidebarMenu>
              </SidebarGroupContent>
            </SidebarGroup>
          )}
        </Each>

        <SidebarSeparator class="mx-3 my-2" />
        </View>

        <AgentLanesSection state={s} />

        <View class="flex-1 flex-col px-2 min-h-0">
          <View class="flex-row items-center justify-between px-2 pb-1.5">
            <View class="flex-row items-center gap-1.5">
              <Text class="text-[11px] text-faint" style={{ fontWeight: 550 }}>{t("mission.recentTasks")}</Text>
              <Text class="text-[11px] text-faint">{String(visibleTasks().length)}</Text>
            </View>
            <Button
              variant="ghost"
              size="xs"
              testID="runs-open-all"
              accessibilityLabel={t("action.viewAllTaskHistory")}
              onPress={() => s.selectNav("runs")}
              class="h-[22px] px-1.5 text-[11px] text-muted-foreground"
            >
              <Text class="text-[11px] text-muted-foreground">{t("common.all")}</Text>
            </Button>
          </View>
          <View class="px-1 pb-2">
            <Input
              value={query()}
              onChange={(e) => query.set(e.value)}
              placeholder={t("mission.searchTasksPlaceholder")}
              accessibilityLabel={t("mission.searchTasks")}
              testID="task-search"
              class="rounded-[7px] border border-border bg-surface-2 px-2.5 text-[12px] text-foreground placeholder:text-faint"
              style={{ height: 28 }}
            />
          </View>

          <Scroll class="flex-1" style={{ minHeight: 0 }}>
            <View class="flex-col gap-0.5 pb-2">
              <If when={groups().length === 0}>
                <Text class="text-[12px] text-muted-foreground p-2">
                  {query().trim() !== "" ? t("mission.noMatchingTasks") : t("chat.emptyTasks")}
                </Text>
              </If>
              <Each of={groups()} key={(g) => g.projectId}>
                {(g) => (
                  <View class="flex-col gap-0.5">
                    <View
                      class={"flex-row items-center gap-1.5 rounded-md px-2 py-1 " + COLOR_MOTION_CLASS + " hover:bg-surface-2"}
                      role="button"
                      accessibilityLabel={t("mission.projectTaskGroupLabel", { name: g().name, n: g().tasks.length })}
                      testID={"task-group-" + g().projectId}
                      onPress={() => toggleGroup(g())}
                    >
                      <View class="shrink-0 text-faint">
                        <Icon name={isExpanded(g()) ? "chevron-down" : "chevron-right"} size={11} />
                      </View>
                      <View class={"shrink-0 " + (g().isCurrent ? "text-accent" : "text-faint")}>
                        <Icon name="folder" size={12} />
                      </View>
                      <Text class={"text-[11px] flex-1 truncate " + (g().isCurrent ? "text-accent font-semibold" : "text-muted-foreground font-medium")}>
                        {g().name}
                      </Text>
                      <Text class="text-[11px] text-faint shrink-0">{String(g().tasks.length)}</Text>
                    </View>
                    <Disclosure open={isExpanded(g())} testID={"task-group-body-" + g().projectId}>
                      <View class="flex-col gap-0.5">
                        <Each of={g().tasks} key={(u) => u.kind + ":" + u.id}>
                          {(u) => {
                            const isMission = () => u().kind === "mission";
                            const active = () =>
                              isMission()
                                ? s.selectedMissionId() === u().id
                                : s.selectedRun() === u().chat?.latestRunId;
                            const openItem = () => {
                              if (u().kind === "mission") void s.openMission(u().id);
                              else void s.loadRun(u().id);
                            };
                            const subtitle = () =>
                              u().mission && (isMission() || u().status === "running" || u().status === "paused")
                                ? `${u().mission ? pipelineLabel(u().mission!.pipeline) : t("common.team")} · ${missionStatusLabel(u().mission ?? u())} · ${relativeTime(u().updatedAt)}`
                                : `${statusLabel(u().status)}${(u().chat?.runCount || 1) > 1 ? t("mission.turnsCount", { n: u().chat!.runCount }) : ""} · ${relativeTime(u().updatedAt)}`;
                            const onDelete = () => {
                              if (u().kind === "mission") {
                                s.askDeleteMission(
                                  u().mission
                                    ? { id: u().id, title: u().title, status: u().status, objective: u().mission?.objective || u().title }
                                    : { id: u().id, title: u().title, status: u().status },
                                );
                              } else if (u().chat) {
                                s.askDeleteTask(u().chat!);
                              }
                            };
                            const deleteID = () => (isMission() ? "mission-delete-" + u().id : "task-delete-" + u().id);
                            const openID = () => (isMission() ? "mission-nav-" + u().id : "task-open-" + u().id);
                            return (
                              <View
                                class={
                                  "flex-row items-center rounded-lg border pl-2.5 pr-1.5 py-1 " + COLOR_MOTION_CLASS + " " +
                                  (active() ? "bg-accent-weak border-transparent" : "border-transparent hover:bg-surface-2")
                                }
                                style={{ minWidth: 0 }}
                              >
                                <View
                                  class="flex-row items-center flex-1 min-w-0 gap-2 py-1"
                                  role="button"
                                  accessibilityLabel={u().title}
                                  testID={openID()}
                                  onPress={openItem}
                                >
                                  <View class="items-center justify-center text-accent w-4 h-4 shrink-0 mt-0.5">
                                    <SwitchView identity={u().status} preset={GLYPH_IN}>
                                      {isMission() ? (
                                        <Icon name="users" size={13} />
                                      ) : (
                                        <View class="rounded-full" style={{ width: 6, height: 6, backgroundColor: dotColor(u().status) }} />
                                      )}
                                    </SwitchView>
                                  </View>
                                  <View class="flex-col flex-1 min-w-0 gap-0.5">
                                    <View class="flex-row items-center">
                                      <Text class={"text-xs flex-1 truncate " + (active() ? "text-accent font-semibold" : "text-foreground font-medium")}>
                                        {u().title}
                                      </Text>
                                    </View>
                                    <Text class="text-xs text-muted-foreground truncate">
                                      {subtitle()}
                                    </Text>
                                  </View>
                                </View>
                                <Button
                                  variant="ghost"
                                  size="icon-xs"
                                  accessibilityLabel={isMission() ? t("action.deleteTeamTask", { title: u().title }) : t("mission.deleteTaskLabel", { title: u().title })}
                                  testID={deleteID()}
                                  onPress={onDelete}
                                  class="ml-1 rounded-md text-faint hover:text-danger shrink-0"
                                >
                                  <Icon name="trash-2" size={12} />
                                </Button>
                              </View>
                            );
                          }}
                        </Each>
                      </View>
                    </Disclosure>
                  </View>
                )}
              </Each>
            </View>
          </Scroll>
        </View>
      </View>

      <SidebarFooter class="px-3 py-2 border-t border-border">
        <View class="flex-row items-center gap-2">
          <Button
            variant="ghost"
            size="sm"
            onPress={() => s.openSettings()}
            testID="sidebar-settings"
            accessibilityLabel={t("action.openSettings")}
            class="flex-1 justify-start rounded-[7px] px-2 text-muted-foreground hover:text-foreground"
          >
            <Icon name="settings" size={14} />
            <Text class="text-[12.5px] text-muted-foreground ml-2 flex-1 text-left">{t("common.settings")}</Text>
          </Button>
          <Button
            variant="ghost"
            size="sm"
            onPress={() => s.openSettings("mcp")}
            testID="sidebar-mcp"
            accessibilityLabel={t("settings.mcpServerConfig")}
            class="rounded-[7px] px-2 text-muted-foreground hover:text-foreground"
          >
            <Icon name="terminal" size={13} />
            <Text class="text-[12px] text-muted-foreground ml-1.5">MCP</Text>
          </Button>
        </View>
      </SidebarFooter>
    </ShSidebar>
  );
}
