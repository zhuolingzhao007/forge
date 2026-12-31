import { effect, Scroll, Text, View } from "nsh";
import { Popover } from "../ui/overlays";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { Btn } from "../ui/primitives";
import { CONTROL_MOTION_CLASS } from "../ui/motion";
import { t } from "../i18n";

/** Per-conversation agent preset picker shown in the composer footer. */
export function AgentPopover(props: {
  state: AppState;
  value: () => string;
  onChange: (value: string) => void;
  open: () => boolean;
  setOpen: (v: boolean) => void;
  disabled?: boolean;
}) {
  const s = props.state;
  const current = () =>
    props.value() === "auto" ? null : s.agents().find((agent) => agent.id === props.value() || agent.alias === props.value()) || null;
  const label = () => {
    const a = current();
    if (a) return a.name;
    if (props.value() === "auto") return t("common.auto");
    return props.value();
  };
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
          accessibilityLabel={t("chat.selectAgentPreset", { label: label() })}
          testID="composer-agent-trigger"
          style={{ flexShrink: 0 }}
        >
          <View class="text-faint shrink-0">
            <Icon name="sparkles" size={12} />
          </View>
          <Text class="text-[10.5px] text-faint whitespace-nowrap">Agent</Text>
          <Text class="text-[11.5px] text-foreground whitespace-nowrap" style={{ fontWeight: 600 }}>
            {label()}
          </Text>
          <View class="text-faint shrink-0">
            <Icon name="chevron-down" size={11} />
          </View>
        </View>
      }
    >
      <View class="flex-col" style={{ width: 300 }}>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11, fontWeight: 600 }}>
          {t("chat.sessionAgentPreset")}
        </Text>
        <Scroll class="flex-col" style={{ maxHeight: 300 }}>
          <Btn variant="item" active={props.value() === "auto"} onPress={() => pick("auto")} testID="agent-option-auto">
            <View class="flex-col flex-1" style={{ minWidth: 0 }}>
              <Text class="text-[12.5px] text-foreground">{t("common.autoDefault")}</Text>
              <Text class="text-[11px] text-muted-foreground">{t("settings.generalAgentDefaultDesc")}</Text>
            </View>
            <If when={props.value() === "auto"}>
              <View class="text-accent">
                <Icon name="check" size={13} />
              </View>
            </If>
          </Btn>
          <Each of={s.agents()} key={(agent) => agent.id}>
            {(agent) => (
              <Btn
                variant="item"
                active={props.value() === agent().id || props.value() === agent().alias}
                onPress={() => pick(agent().id)}
                testID={"agent-option-" + agent().alias}
              >
                <View class="flex-col flex-1" style={{ minWidth: 0 }}>
                  <View class="flex-row items-center gap-1.5">
                    <Text class="text-[12.5px] text-foreground truncate" style={{ fontWeight: 550 }}>
                      {agent().name}
                    </Text>
                    <If when={agent().builtin}>
                      <Text class="text-[10px] text-faint">{t("common.builtIn")}</Text>
                    </If>
                  </View>
                  <Text class="text-[11px] text-muted-foreground truncate">
                    {agent().description || agent().alias}
                  </Text>
                </View>
                <If when={props.value() === agent().id || props.value() === agent().alias}>
                  <View class="text-accent">
                    <Icon name="check" size={13} />
                  </View>
                </If>
              </Btn>
            )}
          </Each>
        </Scroll>
      </View>
    </Popover>
  );
}
