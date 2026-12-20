import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { PendingApproval } from "../../types";
import { Btn, Chip } from "../../ui/primitives";

/** 团队任务内的审批卡片：批准后放行当前工具调用。 */
export function TeamApprovalCard(props: { s: AppState; approval: () => PendingApproval }) {
  const a = () => props.approval();
  return (
    <View class="flex-col gap-1.5 rounded-[8px] border border-warning bg-warning-weak px-3 py-2.5">
      <View class="flex-row items-center gap-1.5">
        <View class="text-warning">
          <Icon name="shield-check" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>需要审批</Text>
        <Chip label="等待确认" tone="warning" />
      </View>
      <Text class="text-[12.5px] text-foreground">{a().summary}</Text>
      <If when={a().path !== ""}>
        <Text class="font-mono text-[11.5px] text-muted-foreground">{a().path}</Text>
      </If>
      <View class="flex-row items-center gap-2 pt-0.5">
        <Btn variant="primary" onPress={() => void props.s.approve(a().id, true)}>
          <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>批准并运行</Text>
        </Btn>
        <Btn onPress={() => void props.s.approve(a().id, false)}>
          <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>拒绝</Text>
        </Btn>
      </View>
    </View>
  );
}
