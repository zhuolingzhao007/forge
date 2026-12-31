import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { PendingApproval } from "../../types";
import { Btn, Chip } from "../../ui/primitives";
import { t } from "../../i18n";

/** Approval prompt for a tool call waiting under the Ask policy. */
export function ApprovalCard(props: {
  pending: () => PendingApproval;
  onDecide: (id: string, allow: boolean, remember?: boolean) => void;
  heading?: string;
  chipLabel?: string;
  allowLabel?: string;
  denyLabel?: string;
  hideRemember?: boolean;
  allowTestID?: string;
  denyTestID?: string;
}) {
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-[9px]">
        <View class="text-warning">
          <Icon name="shield-check" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{props.heading || t("status.approvalRequired")}</Text>
        <Chip label={props.chipLabel || t("status.awaitingConfirmationLabel")} tone="warning" />
      </View>
      <View class="flex-col gap-2 px-3 py-2.5">
        <Text class="text-[12.5px] text-foreground">{props.pending().summary}</Text>
        <If when={props.pending().path !== ""}>
          <Text class="font-mono text-[11.5px] text-muted-foreground">{props.pending().path}</Text>
        </If>
        <View class="flex-row items-center gap-2 pt-1">
          <Btn variant="primary" onPress={() => props.onDecide(props.pending().id, true)} testID={props.allowTestID || "approve-allow"}>
            <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>{props.allowLabel || t("action.approveAndRun")}</Text>
          </Btn>
          <If when={!props.hideRemember}>
            <Btn variant="pill" onPress={() => props.onDecide(props.pending().id, true, true)} testID="approve-remember">
              <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{t("action.alwaysAllow")}</Text>
            </Btn>
          </If>
          <Btn onPress={() => props.onDecide(props.pending().id, false)} testID={props.denyTestID || "approve-deny"}>
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{props.denyLabel || t("action.reject")}</Text>
          </Btn>
        </View>
      </View>
    </View>
  );
}
