import { Text, View } from "nsh";
import type { AttachmentMeta, QueuedFollowUp as QueuedFollowUpModel } from "../../types";
import { AttachmentChip } from "../../ui/attachments";
import { Chip, IconBtn } from "../../ui/primitives";
import { EntryView } from "../../ui/MotionView";
import { CARD_IN } from "../../ui/motion";
import { t } from "../../i18n";

/** A follow-up waiting for the active run to finish; removable until it is sent. */
export function QueuedFollowUp(props: { item: () => QueuedFollowUpModel; onRemove: () => void; animateEntry?: boolean; delay?: number }) {
  const it = () => props.item();
  const attachments = (): AttachmentMeta[] =>
    (it().attachments || []).map((a) => ({ name: a.name, kind: a.kind, mimeType: a.mimeType, size: a.size }));
  return (
    <EntryView enabled={!!props.animateEntry} preset={CARD_IN} delay={props.delay} class="flex-row gap-[10px]" testID={"followup-card-" + it().id}>
      <View
        class="items-center justify-center rounded-[7px] bg-border"
        style={{ width: 24, height: 24, flexShrink: 0, marginTop: 1 }}
      >
        <Text class="text-[11px] text-muted-foreground" style={{ fontWeight: 650 }}>{t("common.you")}</Text>
      </View>
      <View class="flex-1 flex-col" style={{ minWidth: 0 }}>
        <View class="flex-row items-center gap-1.5 mb-[3px]">
          <Text class="text-[11.5px] text-muted-foreground">{t("common.you")}</Text>
          <Chip label={t("status.queued")} tone="accent" />
          <Text class="text-[11px] text-faint truncate" style={{ minWidth: 0 }}>
            {t("chat.autoSendAfterReply")}
          </Text>
          <View style={{ flex: 1 }} />
          <IconBtn
            variant="icon-danger"
            name="x"
            label={t("action.cancelFollowUp")}
            size={12}
            onPress={props.onRemove}
            testID={"followup-remove-" + it().id}
          />
        </View>
        <View class="rounded-[10px] border border-dashed border-border-strong bg-surface-2 px-3 py-[9px]">
          <Text class="text-[13px] text-foreground" style={{ lineHeight: 19.5 }}>{it().text}</Text>
          <If when={(it().attachments || []).length > 0}>
            <View class="flex-row flex-wrap gap-1.5 pt-2 mt-2 border-t border-border">
              <Each of={attachments()} key={(a, i) => a.name + ":" + i}>
                {(att) => <AttachmentChip att={() => att()} />}
              </Each>
            </View>
          </If>
        </View>
      </View>
    </EntryView>
  );
}
