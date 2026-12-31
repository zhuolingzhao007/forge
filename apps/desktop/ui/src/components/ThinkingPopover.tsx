import { effect, Text, View } from "nsh";
import { Popover } from "../ui/overlays";
import { Icon } from "ui-native";
import { THINKING_LEVELS } from "../lib/options";
import { thinkingLevelLabel } from "../ui/format";
import { Btn } from "../ui/primitives";
import { CONTROL_MOTION_CLASS } from "../ui/motion";
import { t } from "../i18n";

/** Per-conversation reasoning-effort picker shown in the composer footer. */
export function ThinkingPopover(props: {
  value: () => string;
  onChange: (value: string) => void;
  open: () => boolean;
  setOpen: (v: boolean) => void;
  disabled?: boolean;
}) {
  const pick = (value: string) => {
    if (props.disabled) return;
    props.setOpen(false);
    if (value !== props.value()) props.onChange(value);
  };
  effect(() => {
    if (!props.disabled || !props.open()) return;
    const timer = setTimeout(() => {
      if (props.disabled && props.open()) props.setOpen(false);
    }, 0);
    return () => clearTimeout(timer);
  });
  return (
    <Popover
      open={props.open()}
      onOpenChange={(e) => {
        if (props.disabled && e.open) return;
        props.setOpen(e.open);
      }}
      placement="top"
      align="start"
      offset={6}
      popupClass="bg-surface border border-border rounded-[10px] p-1.5"
      popupStyle={{ boxShadow: "0 8px 24px rgba(16,24,40,0.12), 0 2px 6px rgba(16,24,40,0.06)" }}
      trigger={
        <View
          class={
            "flex-row items-center gap-1 h-[28px] rounded-[8px] px-[5px] " + (props.disabled ? "" : CONTROL_MOTION_CLASS + " ") +
            (props.disabled
              ? "opacity-55"
              : "hover:bg-surface hover:shadow-[0_1px_2px_rgba(16,24,40,0.06)]")
          }
          role="button"
          accessibilityLabel={t("chat.selectReasoningEffortLabel", { label: thinkingLevelLabel(props.value()) })}
          testID="composer-thinking-trigger"
          style={{ flexShrink: 0 }}
        >
          <View class="text-faint shrink-0">
            <Icon name="sliders-horizontal" size={12} />
          </View>
          <Text class="text-[10.5px] text-faint whitespace-nowrap">{t("chat.thinking")}</Text>
          <Text class="text-[11.5px] text-foreground whitespace-nowrap" style={{ fontWeight: 600 }}>
            {thinkingLevelLabel(props.value())}
          </Text>
          <View class="text-faint shrink-0">
            <Icon name="chevron-down" size={11} />
          </View>
        </View>
      }
    >
      <View class="flex-col" style={{ width: 300 }}>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11, fontWeight: 600 }}>
          {t("chat.reasoningEffortLabel")}
        </Text>
        <Each of={THINKING_LEVELS} key={(o) => o.value}>
          {(option) => (
            <Btn
              variant="item"
              active={props.value() === option().value}
              onPress={() => pick(option().value)}
              testID={"thinking-option-" + option().value}
            >
              <Text class="flex-1 text-[12.5px] text-foreground">{t(option().title)}</Text>
              <If when={props.value() === option().value}>
                <View class="text-accent">
                  <Icon name="check" size={13} />
                </View>
              </If>
            </Btn>
          )}
        </Each>
        <Text class="text-[10.5px] text-faint px-2 pt-1 pb-0.5" style={{ lineHeight: 15 }}>
          {t("chat.effortNote")}
        </Text>
      </View>
    </Popover>
  );
}
