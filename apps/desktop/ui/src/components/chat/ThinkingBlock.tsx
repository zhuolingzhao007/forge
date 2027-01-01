import { Text, View } from "nsh";
import { Icon } from "ui-native";
import { ActivityDots } from "../../ui/activity";
import { t } from "../../i18n";
import { Disclosure } from "../../ui/Disclosure";
import { COLOR_MOTION_CLASS } from "../../ui/motion";

/** Collapsible reasoning block: streams open while the model reasons, folds once the reply starts. */
export function ThinkingBlock(props: {
  scope: () => string;
  text: () => string;
  streaming: () => boolean;
  open: () => boolean;
  onToggle: () => void;
}) {
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
      <View
        class={`flex-row items-center gap-2 px-3 py-[8px] ${COLOR_MOTION_CLASS} hover:bg-surface-2`}
        role="button"
        accessibilityLabel={props.open() ? t("action.collapseReasoning") : t("action.expandReasoning")}
        testID={"thinking-" + props.scope()}
        onPress={() => props.onToggle()}
      >
        <View class="text-muted-foreground">
          <Icon name="sparkles" size={14} />
        </View>
        <View class="flex-row items-center gap-1.5 flex-1" style={{ minWidth: 0 }}>
          <Text class="text-[12px] text-muted-foreground truncate" style={{ fontWeight: 550 }}>
            {props.streaming() ? t("status.thinkingTitle") : t("chat.reasoningProcess")}
          </Text>
          <If when={props.streaming()}>
            <ActivityDots />
          </If>
        </View>
        <Text class="text-[11.5px] text-muted-foreground">{props.open() ? t("action.collapse") : t("action.expand")}</Text>
        <View class="text-muted-foreground">
          <Icon name={props.open() ? "chevron-up" : "chevron-down"} size={14} />
        </View>
      </View>
      <Disclosure open={props.open()}>
        <View class="border-t border-border px-3 py-2.5">
          <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 19 }}>
            {props.text()}
          </Text>
        </View>
      </Disclosure>
    </View>
  );
}
