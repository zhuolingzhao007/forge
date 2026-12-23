import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { RunPlan } from "../../types";
import { Btn, Chip } from "../../ui/primitives";

/** Execution plan submitted by the agent via submit_plan; can be handed off to a Mission. */
export function PlanCard(props: { plan: () => RunPlan; onRunTeam: () => void }) {
  const tasks = () => (props.plan().plan?.tasks || []);
  const objective = () => props.plan().plan?.objective || "";
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-[9px]">
        <View class="text-accent">
          <Icon name="list" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>执行计划</Text>
        <Chip label={`Mission · ${tasks().length} 个任务`} tone="accent" />
        <View class="flex-1" />
        <Btn variant="primary" onPress={() => props.onRunTeam()} testID="plan-run-team">
          <Icon name="play" size={11} />
          <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>创建团队任务</Text>
        </Btn>
      </View>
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
          <Text class="text-[12px] text-muted-foreground">计划里没有任务</Text>
        </If>
      </View>
    </View>
  );
}
