import { signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import { agentDomId } from "../../lib/agentLanes";
import { Btn } from "../../ui/primitives";
import { Disclosure } from "../../ui/Disclosure";
import { COLOR_MOTION_CLASS } from "../../ui/motion";
import { t } from "../../i18n";

/** Sidebar section listing fixed-role agent lanes plus custom role management. */
export function AgentLanesSection(props: { state: AppState }) {
  const s = props.state;
  const expanded = signal(true);
  const isActive = (agentId: string) => s.activeLane()?.agentId === agentId;

  return (
    <View class="shrink-0 flex-col px-2 pb-1" testID="agent-lanes-section">
      <View class="flex-row items-center justify-between gap-1 px-2 pb-1">
        <View
          class={"flex-row items-center gap-1.5 flex-1 min-w-0 rounded-md py-1 " + COLOR_MOTION_CLASS}
          role="button"
          accessibilityLabel={t("agentLanes.sectionTitle")}
          accessibilityState={{ expanded: expanded() }}
          testID="agent-lanes-toggle"
          onPress={() => expanded.set(!expanded())}
        >
          <View class="shrink-0 text-faint">
            <Icon name={expanded() ? "chevron-down" : "chevron-right"} size={11} />
          </View>
          <Text class="text-[11px] text-faint font-medium flex-1 truncate" style={{ fontWeight: 550 }}>
            {t("agentLanes.sectionTitle")}
          </Text>
        </View>
        <Btn
          size="xs"
          class="h-[22px] px-1.5 text-[11px]"
          testID="agent-lane-new-role"
          accessibilityLabel={t("agentLanes.newRole")}
          onPress={() => s.openRoleEditor(null)}
        >
          <Text class="text-[11px] text-muted-foreground">{t("agentLanes.newRole")}</Text>
        </Btn>
      </View>

      <Disclosure open={expanded()} testID="agent-lanes-disclosure">
        <View class="flex-col gap-0.5">
          <Each of={s.agents()} key={(agent) => agent.id}>
            {(agent) => (
              <View
                class={
                  "flex-row items-center rounded-md pr-1 " + COLOR_MOTION_CLASS + " " +
                  (isActive(agent().id) ? "bg-accent-weak" : "hover:bg-surface-2")
                }
              >
                <View
                  class="flex-row items-center gap-2 flex-1 min-w-0 rounded-md px-2 py-1"
                  role="button"
                  accessibilityLabel={agent().name}
                  testID={"agent-lane-item-" + agentDomId(agent().id)}
                  onPress={() => void s.openAgentLane(agent().id)}
                >
                  <View
                    class={"rounded-full shrink-0 " + (isActive(agent().id) ? "bg-accent" : "bg-faint")}
                    style={{ width: 6, height: 6 }}
                  />
                  <Text
                    class={"text-[12px] flex-1 truncate " + (isActive(agent().id) ? "text-accent font-medium" : "text-foreground")}
                  >
                    {agent().name}
                  </Text>
                </View>
                <Btn
                  variant="icon-sm"
                  testID={"agent-lane-edit-" + agentDomId(agent().id)}
                  accessibilityLabel={t("agentLanes.editRole") + " " + agent().name}
                  onPress={() => s.openRoleEditor(agent().id)}
                >
                  <Icon name="square-pen" size={12} />
                </Btn>
              </View>
            )}
          </Each>
        </View>
      </Disclosure>
    </View>
  );
}
