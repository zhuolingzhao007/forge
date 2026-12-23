import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { PendingApproval } from "../../types";
import { Btn, Chip } from "../../ui/primitives";

/** Approval prompt for a tool call waiting under the Ask policy. */
export function ApprovalCard(props: { pending: () => PendingApproval; onDecide: (id: string, allow: boolean, remember?: boolean) => void }) {
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-[9px]">
        <View class="text-warning">
          <Icon name="shield-check" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>需要审批</Text>
        <Chip label="等待确认" tone="warning" />
      </View>
      <View class="flex-col gap-2 px-3 py-2.5">
        <Text class="text-[12.5px] text-foreground">{props.pending().summary}</Text>
        <If when={props.pending().path !== ""}>
          <Text class="font-mono text-[11.5px] text-muted-foreground">{props.pending().path}</Text>
        </If>
        <View class="flex-row items-center gap-2 pt-1">
          <Btn variant="primary" onPress={() => props.onDecide(props.pending().id, true)} testID="approve-allow">
            <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>批准并运行</Text>
          </Btn>
          <Btn variant="pill" onPress={() => props.onDecide(props.pending().id, true, true)} testID="approve-remember">
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>总是允许</Text>
          </Btn>
          <Btn onPress={() => props.onDecide(props.pending().id, false)} testID="approve-deny">
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>拒绝</Text>
          </Btn>
        </View>
      </View>
    </View>
  );
}
