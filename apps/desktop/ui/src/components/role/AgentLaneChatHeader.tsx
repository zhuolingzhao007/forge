import { Text, View } from "nsh";
import type { AppState } from "../../store";
import type { AgentLane } from "../../types/agentTeam";
import { Chip } from "../../ui/primitives";
import { t } from "../../i18n";

function laneRoleName(s: AppState, lane: AgentLane): string {
  return s.agents().find((a) => a.id === lane.agentId)?.name || lane.title;
}

/** Banner shown above a fixed-role lane conversation, including its fixed role identity. */
export function AgentLaneChatHeader(props: { s: AppState; lane: () => AgentLane }) {
  const roleName = () => laneRoleName(props.s, props.lane());
  return (
    <View testID="agent-lane-chat-header" class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface-2 px-3.5 py-2.5 mb-3">
      <View class="flex-row items-center justify-between gap-2">
        <View class="flex-row items-center gap-2 min-w-0 flex-1">
          <Chip label={t("agentLanes.roleFixedLabel")} tone="accent" />
          <Text testID="agent-lane-fixed-role" class="text-[13px] text-foreground font-semibold truncate">
            {roleName()}
          </Text>
        </View>
        <View
          role="button"
          class="text-[11px] text-muted-foreground hover:text-foreground"
          accessibilityLabel={t("agentLanes.backToChat")}
          testID="agent-lane-back"
          onPress={() => props.s.newTask()}
        >
          <Text class="text-[11px] text-muted-foreground">{t("agentLanes.backToChat")}</Text>
        </View>
      </View>
      <Text testID="agent-lane-chat-hint" class="text-[12px] text-muted-foreground">
        {t("agentLanes.laneChatHint", { name: roleName() })}
      </Text>
    </View>
  );
}

/** Empty-state welcome card for a lane that has no turns yet. */
export function AgentLaneWelcome(props: { lane: () => AgentLane; s: AppState }) {
  const roleName = () => laneRoleName(props.s, props.lane());
  return (
    <View class="flex-col gap-2 rounded-[12px] border border-border bg-surface px-4 py-4 mb-4">
      <Text class="text-[15px] text-foreground font-semibold">{t("agentLanes.laneWelcomeTitle", { name: roleName() })}</Text>
      <Text class="text-[13px] text-muted-foreground">{t("agentLanes.laneWelcomeBody")}</Text>
    </View>
  );
}
