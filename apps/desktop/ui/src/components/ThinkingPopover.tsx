import { effect, Text, View } from "nsh";
import { Popover } from "nsh/base";
import { Icon } from "ui-native";
import { THINKING_LEVELS } from "../lib/options";
import type { AppState } from "../store";
import { thinkingLevelLabel } from "../ui/format";
import { Btn } from "../ui/primitives";

/** Per-conversation reasoning-effort picker shown inside the composer. */
export function ThinkingPopover(props: {
  state: AppState;
  open: () => boolean;
  setOpen: (v: boolean) => void;
  disabled?: boolean;
}) {
  const s = props.state;
  const pick = (value: string) => {
    if (props.disabled) return;
    props.setOpen(false);
    if (value !== s.thinkingLevel()) s.setThinkingLevel(value);
  };
  effect(() => {
    if (props.disabled && props.open()) props.setOpen(false);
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
      popupClass="bg-surface border border-border rounded-[10px] p-1.5 transition duration-150"
      popupStartingClass="opacity-0 translate-y-1"
      popupEndingClass="opacity-0 translate-y-1"
      popupStyle={{ boxShadow: "0 8px 24px rgba(16,24,40,0.12), 0 2px 6px rgba(16,24,40,0.06)" }}
      trigger={
        <View
          class={
            "flex-row items-center gap-1.5 h-[28px] rounded-[8px] border border-border bg-surface px-2 transition duration-150 " +
            (props.disabled ? "opacity-55" : "active:scale-[0.98] hover:border-border-strong hover:bg-surface-2")
          }
          role="button"
          accessibilityLabel={`选择思考程度：${thinkingLevelLabel(s.thinkingLevel())}`}
          testID="composer-thinking-trigger"
        >
          <View class="text-muted-foreground">
            <Icon name="sliders-horizontal" size={12} />
          </View>
          <Text class="text-[11px] text-muted-foreground">思考</Text>
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
            {thinkingLevelLabel(s.thinkingLevel())}
          </Text>
          <View class="text-muted-foreground">
            <Icon name="chevron-down" size={11} />
          </View>
        </View>
      }
    >
      <View class="flex-col" style={{ width: 300 }}>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11, fontWeight: 600 }}>
          本次对话思考程度
        </Text>
        <Each of={THINKING_LEVELS} key={(o) => o.value}>
          {(option) => (
            <Btn
              variant="item"
              active={s.thinkingLevel() === option().value}
              onPress={() => pick(option().value)}
              testID={"thinking-option-" + option().value}
            >
              <Text class="flex-1 text-[12.5px] text-foreground">{option().title}</Text>
              <If when={s.thinkingLevel() === option().value}>
                <View class="text-accent">
                  <Icon name="check" size={13} />
                </View>
              </If>
            </Btn>
          )}
        </Each>
        <Text class="text-[10.5px] text-faint px-2 pt-1 pb-0.5" style={{ lineHeight: 15 }}>
          默认 中（medium），模型不支持的档位由 Pi 自动调整；仅作用于当前对话，不影响其他对话或新对话默认值。
        </Text>
      </View>
    </Popover>
  );
}
