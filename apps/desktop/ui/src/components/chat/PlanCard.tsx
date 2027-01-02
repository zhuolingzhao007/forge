import { signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { RunPlan } from "../../types";
import { Btn, Chip } from "../../ui/primitives";
import { Disclosure } from "../../ui/Disclosure";
import { AnimatedIcon, SwitchView } from "../../ui/MotionView";
import { t } from "../../i18n";

/** Execution plan submitted by the agent via submit_plan; can be handed off to a Mission. */
export function PlanCard(props: { plan: () => RunPlan; disabled?: boolean; allowTeam?: boolean; onRunTeam: () => void }) {
  const open = signal(true);
  const tasks = () => (props.plan().plan?.tasks || []);
  const objective = () => props.plan().plan?.objective || "";
  return (
    <Disclosure open={open()} class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden" testID="plan-card-reveal" content={
      <View class="flex-col gap-[3px] px-3 py-2.5">
        <If when={objective() !== ""}>
          <Text class="text-[12px] text-muted-foreground pb-1">{objective()}</Text>
        </If>
        <Each of={tasks()} key={(t, i) => (t.localId || "task") + ":" + i}>
          {(task, index) => (
            <View class="flex-row items-center gap-2 py-[2px]">
              <Text class="text-[12px] text-muted-foreground flex-1 truncate">
                {index() + 1}. {task().objective}
              </Text>
              <Text class="text-[11px] text-faint">
                {(task().dependsOn || []).length > 0 ? `depends on ${(task().dependsOn || []).join(", ")}` : task().localId || ""}
              </Text>
            </View>
          )}
        </Each>
        <If when={tasks().length === 0}>
          <Text class="text-[12px] text-muted-foreground">{t("mission.noTasksInPlan")}</Text>
        </If>
      </View>
    }>
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-[9px]">
        <View class="text-accent">
          <Icon name="list" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{t("mission.executionPlan")}</Text>
        <SwitchView identity={tasks().length}><Chip label={t("mission.taskCountLabel", { count: tasks().length })} tone="accent" /></SwitchView>
        <View class="flex-1" />
        <Btn variant="icon-sm" onPress={() => open.update((value) => !value)} accessibilityLabel={open() ? t("action.collapsePlan") : t("action.expandExecutionPlan")} testID="plan-card-toggle">
          <AnimatedIcon name={open() ? "chevron-up" : "chevron-down"} identity={open()} size={13} />
        </Btn>
        <If when={!props.plan().delegated && props.allowTeam !== false}>
          <Btn variant="primary" disabled={props.disabled} onPress={() => props.onRunTeam()} testID="plan-run-team">
            <Icon name="play" size={11} />
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("action.createTeamTask")}</Text>
          </Btn>
        </If>
      </View>

    </Disclosure>
  );
}
