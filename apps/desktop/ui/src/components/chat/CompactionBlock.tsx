import { reduceMotion, Text, View } from "nsh";
import { Icon } from "ui-native";
import { ActivityDots } from "../../ui/activity";
import { formatTokens } from "../../ui/format";
import { Chip } from "../../ui/primitives";
import { Disclosure } from "../../ui/Disclosure";
import { COLOR_MOTION_CLASS, MOTION } from "../../ui/motion";
import { t, msgKey, type MessageKey } from "../../i18n";

const REASON_LABEL: Record<string, MessageKey> = {
  threshold: msgKey("status.autoTriggered"),
  overflow: msgKey("common.overflowRecovery"),
  manual: msgKey("action.manualCompaction"),
};

/** Divider card marking a context compaction (automatic threshold, overflow recovery, or manual). */
export function CompactionBlock(props: {
  scope: () => string;
  reason: () => string;
  tokensBefore: () => number;
  summary: () => string;
  aborted: () => boolean;
  errorMessage: () => string;
  pending: () => boolean;
  open: () => boolean;
  onToggle: () => void;
}) {
  const reasonLabel = () => REASON_LABEL[props.reason()] ? t(REASON_LABEL[props.reason()]) : props.reason() || t("chat.contextCompaction");
  const failed = () => props.errorMessage() !== "" || props.aborted();
  const title = () => {
    if (props.pending()) return t("status.compactingContext");
    if (props.aborted()) return t("status.compactionCancelled");
    if (props.errorMessage() !== "") return t("chat.compactFailed");
    const before = props.tokensBefore();
    return before > 0 ? t("chat.contextCompactedTokens", { tokens: formatTokens(before) }) : t("chat.contextCompactedStatus");
  };
  return (
    <Disclosure
      open={props.open()}
      animate={!props.pending()}
      class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden"
      content={
        <View class="border-t border-border px-3 py-2.5">
          <If when={props.errorMessage() !== ""}>
            <Text class="text-[12px] text-danger" style={{ lineHeight: 19 }}>{props.errorMessage()}</Text>
          </If>
          <If when={props.errorMessage() === "" && props.pending()}>
            <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 19 }}>{t("chat.summarizingHint")}</Text>
          </If>
          <If when={props.errorMessage() === "" && !props.pending()}>
            <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 19 }}>
              {props.aborted() ? t("chat.compactionCancelled") : (props.summary() || t("common.noSummary"))}
            </Text>
          </If>
        </View>
      }
    >
      <View
        class={"flex-row items-center gap-2 px-3 py-[8px] hover:bg-surface-2 " + COLOR_MOTION_CLASS}
        role="button"
        accessibilityLabel={props.open() ? t("action.collapseSummary") : t("action.expandCompactionSummary")}
        testID={"compaction-" + props.scope()}
        onPress={() => props.onToggle()}
      >
        <View class={failed() ? "text-warning" : "text-muted-foreground"}>
          <Icon name="refresh-cw" size={14} />
        </View>
        <View class="flex-row items-center gap-1.5 flex-1" style={{ minWidth: 0 }}>
          <Text class="text-[12px] text-foreground truncate" style={{ fontWeight: 550 }}>{title()}</Text>
          <Chip label={reasonLabel()} />
          <If when={props.pending()}>
            <ActivityDots />
          </If>
        </View>
        <Text class="text-[11.5px] text-muted-foreground">{props.open() ? t("action.collapse") : t("action.expandSummary")}</Text>
        <View class="text-muted-foreground" style={{ transform: [{ rotate: props.open() ? 180 : 0 }], transitionProperty: "transform", transitionDuration: reduceMotion() ? 0 : MOTION.fast }}>
          <Icon name="chevron-down" size={14} />
        </View>
      </View>
    </Disclosure>
  );
}
