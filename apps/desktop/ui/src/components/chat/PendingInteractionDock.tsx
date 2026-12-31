import { View, signal } from "nsh";
import type { AppState } from "../../store";
import type { PendingApproval, PendingPlan, PendingQuestion } from "../../types";
import { ApprovalReviewPanel } from "../timeline/ApprovalReviewPanel";
import { Btn } from "../../ui/primitives";
import { Text } from "nsh";
import { Icon } from "ui-native";
import { EntryView } from "../../ui/MotionView";
import { t } from "../../i18n";
import { CONVERSATION_COLUMN_GUTTER, CONVERSATION_COLUMN_WIDTH } from "../../lib/conversationLayout";

/**
 * Pending chat interactions (approval / ask_user question / plan approval) docked
 * above the composer instead of inline in the transcript, so they stay in view
 * while the run is blocked on the user.
 */
export function PendingInteractionDock(props: { s: AppState }) {
  const s = props.s;
  const collapsed = signal(false);
  const live = () => (s.live() ? s.live()! : null);
  const approval = () => (live()?.pendingApproval ?? null) as PendingApproval | null;
  const question = () => (live()?.pendingQuestion ?? null) as PendingQuestion | null;
  const plan = () => (live()?.pendingPlan ?? null) as PendingPlan | null;
  const any = () => approval() !== null || question() !== null || plan() !== null;
  return (
    <If when={any()}>
      <If when={collapsed()}>
        <View class="flex-row justify-center py-2" style={{ flexShrink: 0 }}>
          <Btn variant="primary" onPress={() => collapsed.set(false)} testID="chat-approval-reopen">
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 600 }}>{t("mission.pendingConfirmationsHint")}</Text>
          </Btn>
        </View>
      </If>
      <If when={!collapsed()}>
        <View
          class="absolute left-0 right-0 bottom-0 items-center"
          style={{
            paddingLeft: CONVERSATION_COLUMN_GUTTER,
            paddingRight: CONVERSATION_COLUMN_GUTTER,
            paddingBottom: 10,
            zIndex: 40,
            pointerEvents: "auto",
          }}
          testID="chat-pending-overlay"
        >
          <EntryView style={{ width: "100%", maxWidth: CONVERSATION_COLUMN_WIDTH, minWidth: 0 }}>
            <ApprovalReviewPanel
              s={s}
              chatPlan={() => ((s.live()?.pendingPlan ?? null) as PendingPlan | null)}
              chatApproval={() => ((s.live()?.pendingApproval ?? null) as PendingApproval | null)}
              chatQuestion={() => ((s.live()?.pendingQuestion ?? null) as import("../../types").PendingQuestion | null)}
              onClose={() => collapsed.set(true)}
              onSetConfirmMode={() => {}}
            />
          </EntryView>
        </View>
      </If>
    </If>
  );
}
