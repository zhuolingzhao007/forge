import { Scroll, signal, Text, View } from "nsh";
import { Input } from "../../ui/input";
import { Icon } from "ui-native";
import type { PendingPlan } from "../../types";
import { Btn, Chip } from "../../ui/primitives";
import { t } from "../../i18n";

/** Approval gate for a submitted plan: approve to let the agent start, or reject with feedback. */
export function PlanApprovalCard(props: {
  pending: () => PendingPlan;
  onDecide: (id: string, approved: boolean, feedback: string) => void;
}) {
  const p = () => props.pending();
  const plan = () => p().plan || {};
  const tasks = () => plan().tasks || [];
  const criteria = () => plan().acceptanceCriteria || [];
  const feedback = signal("");
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-primary bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border bg-accent-weak px-3 py-[9px]">
        <View class="text-accent">
          <Icon name="list" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{t("status.planAwaitingApprovalLabel")}</Text>
        <Chip label={t("status.awaitingConfirmationLabel")} tone="accent" />
      </View>
      <View class="flex-col gap-2 px-3 py-2.5">
        <If when={!!plan().objective}>
          <Text class="text-[12.5px] text-foreground" style={{ lineHeight: 19 }}>
            {plan().objective || ""}
          </Text>
        </If>
        <View class="flex-col gap-1">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
            {t("mission.executionStepsCount", { count: tasks().length })}
          </Text>
          <Scroll class="flex-col" style={{ maxHeight: 220 }}>
            <View class="flex-col gap-1">
              <Each of={tasks()} key={(task, i) => (task.localId || "task") + ":" + i}>
                {(task, index) => (
                  <View class="flex-col gap-[1px] rounded-[7px] border border-border bg-surface-2 px-2 py-[5px]">
                    <Text class="text-[12px] text-foreground">
                      {index() + 1}. {task().objective || ""}
                    </Text>
                    <If when={(task().dependsOn || []).length > 0 || (task().writeScope || []).length > 0 || !!task().kind}>
                      <Text class="font-mono text-[10.5px] text-faint truncate">
                        {[
                          task().kind || "",
                          (task().dependsOn || []).length > 0 ? `depends on ${(task().dependsOn || []).join(", ")}` : "",
                          (task().writeScope || []).length > 0 ? `scope ${(task().writeScope || []).join(", ")}` : "",
                        ]
                          .filter(Boolean)
                          .join(" · ")}
                      </Text>
                    </If>
                  </View>
                )}
              </Each>
            </View>
          </Scroll>
        </View>
        <If when={criteria().length > 0}>
          <View class="flex-col gap-[2px]">
            <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
              {t("mission.acceptanceCriteria")}
            </Text>
            <Each of={criteria()} key={(ac) => ac.id}>
              {(ac) => (
                <Text class="text-[11.5px] text-muted-foreground truncate">· {ac().description}</Text>
              )}
            </Each>
          </View>
        </If>
        <View class="flex-col gap-1.5 pt-0.5">
          <View class="flex-col">
            <Input
              value={feedback()}
              onChange={(e) => feedback.set(e.value)}
              placeholder={t("chat.rejectFeedbackPlaceholder")}
              accessibilityLabel={t("chat.planFeedback")}
              class="text-[12.5px] text-foreground"
              style={{ height: 32 }}
            />
          </View>
          <View class="flex-row items-center gap-2">
            <Btn
              variant="primary"
              onPress={() => props.onDecide(p().id, true, "")}
              testID="plan-approve"
            >
              <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("action.approveAndExecute")}</Text>
            </Btn>
            <Btn onPress={() => props.onDecide(p().id, false, feedback())} testID="plan-reject">
              <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{t("action.rejectWithFeedback")}</Text>
            </Btn>
          </View>
        </View>
      </View>
    </View>
  );
}
