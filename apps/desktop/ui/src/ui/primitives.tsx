import type { JSX, ViewStyle } from "nsh";
import { reduceMotion, Text, token, View } from "nsh";
import { Button as ShButton } from "./shadcn";
import type { ButtonSize as ShButtonSize, ButtonVariant as ShButtonVariant } from "nsh-shadcn";
// shadcn lacks searchable Select, radio row children/axis and Switch thumb/hitSlop props.
import { Radio, RadioGroup, Select, Switch as BaseSwitch } from "nsh/base";
import { Icon } from "ui-native";
import { inputClass } from "./input";
import { COLOR_MOTION_CLASS, CONTROL_MOTION_CLASS, MOTION, POPUP_END_CLASS, POPUP_MOTION_CLASS, POPUP_START_CLASS } from "./motion";
import { t } from "../i18n";

export { inputClass } from "./input";

export type BtnVariant =
  | "default"
  | "primary"
  | "pill"
  | "icon"
  | "nav"
  | "item"
  | "suggest"
  | "send"
  | "stop"
  | "danger"
  | "icon-sm"
  | "icon-danger";

/** Unified button facade backed by `nsh-shadcn` `Button` (preserves all existing variants and testIDs). */
export function Btn(props: {
  variant?: BtnVariant;
  size?: "xs" | "sm";
  active?: boolean;
  disabled?: boolean;
  onPress?: () => void;
  accessibilityLabel?: string;
  testID?: string;
  style?: ViewStyle;
  class?: string;
  children?: JSX.Element;
}) {
  const mapped = (): { variant: ShButtonVariant; size: ShButtonSize; className: string } => {
    const base = mappedBase();
    if (!props.size) return base;
    const cleaned = base.className.replace(/^h-\[28px\] |^h-7 /, "");
    if (props.size === "xs") return { variant: base.variant, size: "xs", className: cleaned };
    return { variant: base.variant, size: "sm", className: cleaned + " h-7" };
  };
  const mappedBase = (): { variant: ShButtonVariant; size: ShButtonSize; className: string } => {
    const active = !!props.active;
    switch (props.variant || "default") {
      case "primary":
        return { variant: "default", size: "sm", className: "rounded-[8px] bg-primary text-primary-foreground hover:opacity-90 px-3 font-medium" };
      case "danger":
        return { variant: "destructive", size: "sm", className: "rounded-[8px] font-medium" };
      case "send":
        return { variant: "default", size: "icon-sm", className: "rounded-[8px] bg-primary text-primary-foreground" };
      case "stop":
        return { variant: "destructive", size: "icon-sm", className: "rounded-[8px]" };
      case "icon":
        return { variant: "ghost", size: "icon-sm", className: "rounded-[7px] text-muted-foreground hover:bg-surface-2 hover:text-foreground" };
      case "icon-sm":
        return { variant: "ghost", size: "icon-xs", className: "rounded-[6px] text-muted-foreground hover:bg-surface-2 hover:text-foreground" };
      case "icon-danger":
        return { variant: "ghost", size: "icon-xs", className: "rounded-[6px] text-faint hover:bg-danger-weak hover:text-danger" };
      case "nav":
        return {
          variant: "ghost",
          size: "sm",
          className: "w-full justify-start rounded-[7px] px-2.5 font-normal " + (active ? "bg-accent-weak text-accent font-medium hover:bg-accent-weak hover:text-accent" : "text-muted-foreground hover:bg-surface hover:text-foreground"),
        };
      case "item":
        return {
          variant: "ghost",
          size: "sm",
          className: "w-full justify-start rounded-[7px] px-2.5 font-normal " + (active ? "bg-accent-weak text-accent hover:bg-accent-weak hover:text-accent" : "text-foreground hover:bg-surface-2 hover:text-foreground"),
        };
      case "pill":
        return {
          variant: active ? "secondary" : "outline",
          size: "sm",
          className: "h-7 rounded-md px-2.5 font-medium " + (active ? "bg-accent-weak text-accent border-transparent hover:bg-accent-weak hover:text-accent" : "bg-surface border-border text-foreground hover:bg-surface-2 hover:text-foreground"),
        };
      case "suggest":
        return { variant: "outline", size: "sm", className: "rounded-[8px] bg-surface border-border text-foreground font-normal hover:bg-surface-2 hover:text-foreground" };
      default:
        return { variant: "outline", size: "sm", className: "rounded-[8px] bg-surface border-border text-foreground font-medium hover:bg-surface-2 hover:text-foreground" };
    }
  };
  return (
    <ShButton
      variant={mapped().variant}
      size={mapped().size}
      class={mapped().className + (props.class ? " " + props.class : "")}
      style={props.style}
      disabled={props.disabled}
      accessibilityLabel={props.accessibilityLabel}
      testID={props.testID}
      onPress={props.onPress}
    >
      {props.children}
    </ShButton>
  );
}

export function IconBtn(props: {
  name: string;
  label: string;
  size?: number;
  onPress: () => void;
  testID?: string;
  variant?: "icon" | "icon-sm" | "icon-danger";
  disabled?: boolean;
}) {
  return (
    <Btn
      variant={props.variant || "icon"}
      disabled={props.disabled}
      onPress={props.onPress}
      accessibilityLabel={props.label}
      testID={props.testID}
    >
      <Icon name={props.name} size={props.size ?? 15} />
    </Btn>
  );
}

export function Chip(props: {
  label?: string;
  tone?: "default" | "success" | "accent" | "warning" | "danger";
}) {
  const style = () => {
    switch (props.tone) {
      case "success": return { bg: token("success-weak"), fg: token("success"), border: "transparent" };
      case "accent": return { bg: token("accent-weak"), fg: token("accent"), border: "transparent" };
      case "warning": return { bg: token("warning-weak"), fg: token("warning"), border: "transparent" };
      case "danger": return { bg: token("danger-weak"), fg: token("danger"), border: "transparent" };
      default: return { bg: token("surface-2"), fg: token("muted-foreground"), border: token("border") };
    }
  };
  return (
    <View
      class={"flex-row items-center rounded-[6px] px-[7px] py-[2px] " + COLOR_MOTION_CLASS}
      style={{
        flexShrink: 0,
        backgroundColor: style().bg,
        borderWidth: props.tone && props.tone !== "default" ? 0 : 1,
        borderColor: style().border,
        transitionProperty: "background-color, border-color",
        transitionDuration: reduceMotion() ? 0 : MOTION.fast,
      }}
    >
      <Text class="text-[11px] whitespace-nowrap" style={{ color: style().fg, fontWeight: 500, lineHeight: 16, transitionProperty: "color", transitionDuration: reduceMotion() ? 0 : MOTION.fast }}>
        {props.label || ""}
      </Text>
    </View>
  );
}

export function StatusDot(props: { status: string }) {
  const cls = () => {
    const s = props.status;
    if (s === "completed") return "bg-success";
    if (s === "failed") return "bg-danger";
    if (["executing", "running", "verifying", "exploring", "planning", "integrating", "reviewing"].includes(s)) {
      return "bg-primary animate-pulse motion-reduce:animate-none";
    }
    if (["cancelled", "paused", "recovering", "waiting_approval", "created"].includes(s)) return "bg-warning";
    return "bg-faint";
  };
  return <View class={cls() + " rounded-full " + COLOR_MOTION_CLASS} style={{ width: 6, height: 6, flexShrink: 0 }} />;
}

export function FormSelect(props: {
  value: string;
  items: { value: string; title: string; group?: string | null }[];
  onChange: (value: string) => void;
  accessibilityLabel: string;
  testID?: string;
  searchable?: boolean;
  searchPlaceholder?: string;
  searchTestID?: string;
}) {
  const display = () => {
    const item = props.items.find((i) => i.value === props.value);
    return item ? item.title : props.value;
  };
  return (
    <Select
      items={props.items}
      value={props.value}
      onChange={(e) => props.onChange(e.value || "")}
      accessibilityLabel={props.accessibilityLabel}
      testID={props.testID}
      placement="bottom"
      align="start"
      cover={props.searchable ? false : true}
      searchable={props.searchable}
      searchPlaceholder={props.searchPlaceholder ? props.searchPlaceholder : undefined}
      searchAccessibilityLabel={props.searchable ? `${props.accessibilityLabel} ${t("action.search")}` : undefined}
      searchTestID={props.searchTestID}
      searchClass={inputClass + " text-[12.5px]"}
      searchStyle={{ height: 32, marginBottom: 6 }}
      groupClass="px-2 pt-1.5 pb-1 text-[11px] text-muted-foreground"
      listStyle={{ maxHeight: 280 }}
      popupStyle={props.searchable ? { minWidth: 320 } : undefined}
      empty={
        props.searchable ? (
          <View class="px-3 py-3">
            <Text class="text-[12px] text-muted-foreground">{t("common.noMatchingOptions")}</Text>
          </View>
        ) : undefined
      }
      popupClass={"bg-surface border border-border rounded-[10px] p-1.5 origin-top-left " + POPUP_MOTION_CLASS}
      popupStartingClass={POPUP_START_CLASS}
      popupEndingClass={POPUP_END_CLASS}
      itemClass={"rounded-[7px] px-2.5 py-1.5 text-[12.5px] text-foreground focus:bg-surface-2 selected:bg-accent-weak selected:text-accent " + COLOR_MOTION_CLASS}
      style={{ width: "100%" }}
      trigger={
        <View class={"flex-row items-center justify-between gap-2 rounded-[8px] border border-border-strong bg-surface px-2.5 py-2 " + CONTROL_MOTION_CLASS}>
          <Text class="text-[13px] text-foreground truncate">{display()}</Text>
          <Icon name="chevron-down" size={14} />
        </View>
      }
    />
  );
}

export function Field(props: { label: string; children?: JSX.Element }) {
  return (
    <View class="flex-col gap-[5px]">
      <Text class="text-[12px] text-muted-foreground" style={{ fontWeight: 550 }}>{props.label}</Text>
      {props.children}
    </View>
  );
}

export function ChoiceCard(props: {
  active?: boolean;
  icon: string;
  title: string;
  description?: string;
  onPress: () => void;
  testID?: string;
}) {
  const active = () => !!props.active;
  return (
    <ShButton
      class={
        "flex-1 flex-row items-center gap-2.5 rounded-[10px] border px-2.5 py-2.5 text-left " +
        (active() ? "border-primary bg-accent-weak" : "border-border-strong bg-surface hover:border-primary")
      }
      accessibilityLabel={props.title}
      testID={props.testID}
      onPress={() => props.onPress()}
    >
      <View
        class={
          "items-center justify-center rounded-[8px] border " + COLOR_MOTION_CLASS + " " +
          (active() ? "border-transparent bg-surface text-accent" : "border-border bg-surface-2 text-muted-foreground")
        }
        style={{ width: 30, height: 30, flexShrink: 0 }}
      >
        <Icon name={props.icon} size={15} />
      </View>
      <View class="flex-col flex-1" style={{ minWidth: 0 }}>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{props.title}</Text>
        <If when={!!props.description && props.description !== ""}>
          <Text class="text-[11px] text-muted-foreground">{props.description || ""}</Text>
        </If>
      </View>
      <View
        class={"text-accent transition duration-[120ms] motion-reduce:transition-none " + (active() ? "opacity-100 scale-100" : "opacity-0 scale-[0.9]")}
        accessibilityElementsHidden={true}
      >
        <Icon name="check" size={15} />
      </View>
    </ShButton>
  );
}

/** App-owned Switch wrapping nsh/base Switch; label comes from accessibilityLabel. */
export function Switch(props: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  disabled?: boolean;
  testID?: string;
}) {
  return (
    <BaseSwitch
      checked={props.checked}
      disabled={props.disabled}
      accessibilityLabel={props.label}
      testID={props.testID}
      onChange={(e) => {
        if (!props.disabled) props.onChange(e.checked);
      }}
      hitSlop={6}
      trackClass={"w-10 h-5 rounded-full bg-border-strong p-0.5 checked:bg-primary disabled:opacity-40 " + COLOR_MOTION_CLASS}
      thumbClass={`size-4 rounded-full bg-surface shadow-sm transition-transform duration-[${MOTION.fast}ms] checked:translate-x-5 motion-reduce:transition-none`}
    />
  );
}

export type ChoiceOption = { value: string; title: string; description?: string };

/** Vertical radio list wrapping nsh/base RadioGroup + Radio with hairline row dividers. */
export function ChoiceGroup(props: {
  options: ChoiceOption[];
  value: string;
  onChange: (value: string) => void;
  label: string;
  testIDPrefix?: string;
}) {
  return (
    <RadioGroup axis="vertical" class="flex-col" accessibilityLabel={props.label}>
      <Each of={props.options} key={(o) => o.value}>
        {(o, i) => (
          <View class="flex-col">
            <If when={i() > 0}>
              <View class="bg-border" style={{ height: 1 }} />
            </If>
            <Radio
              checked={props.value === o().value}
              onChange={() => props.onChange(o().value)}
              accessibilityLabel={o().title}
              testID={props.testIDPrefix ? props.testIDPrefix + "-" + o().value : undefined}
              class={"flex-row items-start justify-start gap-2.5 w-full rounded-[8px] px-3.5 py-2.5 hover:bg-surface-2 " + COLOR_MOTION_CLASS}
            >
              <View
                class={"rounded-full items-center justify-center " + COLOR_MOTION_CLASS}
                style={{
                  width: 16,
                  height: 16,
                  marginTop: 2,
                  flexShrink: 0,
                  borderWidth: 1.5,
                  borderColor: props.value === o().value ? token("accent") : token("border-strong"),
                }}
              >
                <View
                  class={"rounded-full " + COLOR_MOTION_CLASS}
                  style={{
                    width: 8,
                    height: 8,
                    backgroundColor: props.value === o().value ? token("accent") : token("surface"),
                  }}
                />
              </View>
              <View class="flex-col flex-1 gap-[2px]" style={{ minWidth: 0 }}>
                <Text class="text-[13px] text-foreground" style={{ fontWeight: 550 }}>{o().title}</Text>
                <If when={!!o().description}>
                  <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 17 }}>{o().description || ""}</Text>
                </If>
              </View>
            </Radio>
          </View>
        )}
      </Each>
    </RadioGroup>
  );
}

/** Horizontal segmented choice wrapping nsh/base RadioGroup + Radio. */
export function SegmentedChoice(props: {
  options: { value: string; label: string }[];
  value: string;
  onChange: (value: string) => void;
  label: string;
  testIDPrefix?: string;
}) {
  return (
    <RadioGroup
      axis="horizontal"
      class="flex-row items-center gap-0.5 rounded-[8px] border border-border bg-surface-2 p-0.5"
      accessibilityLabel={props.label}
    >
      <Each of={props.options} key={(o) => o.value}>
        {(o) => (
          <Radio
            checked={props.value === o().value}
            onChange={() => props.onChange(o().value)}
            accessibilityLabel={o().label}
            testID={props.testIDPrefix ? props.testIDPrefix + "-" + o().value : undefined}
            class={`rounded-md px-2.5 py-1 ${COLOR_MOTION_CLASS}`}
            style={{
              backgroundColor: props.value === o().value ? token("accent-weak") : token("surface-2"),
              transitionProperty: "background-color",
              transitionDuration: reduceMotion() ? 0 : MOTION.fast,
              transitionTimingFunction: "ease-out",
            }}
          >
            <Text
              class={`text-xs ${COLOR_MOTION_CLASS}`}
              style={{
                color: props.value === o().value ? token("accent") : token("muted-foreground"),
                fontWeight: props.value === o().value ? 550 : 400,
                transitionProperty: "color",
                transitionDuration: reduceMotion() ? 0 : MOTION.fast,
              }}
            >
              {o().label}
            </Text>
          </Radio>
        )}
      </Each>
    </RadioGroup>
  );
}

/** Selectable list row wrapping nsh/base Button (used for master lists). */
export function ListRow(props: {
  active?: boolean;
  onPress?: () => void;
  accessibilityLabel?: string;
  testID?: string;
  divided?: boolean;
  children?: JSX.Element;
}) {
  return (
    <ShButton
      class={
        "flex-col items-start justify-start w-full px-3 py-2.5 text-left " + COLOR_MOTION_CLASS + " " +
        (props.active ? "bg-accent-weak" : "bg-surface hover:bg-surface-2") +
        (props.divided ? " border-t border-border" : "")
      }
      accessibilityLabel={props.accessibilityLabel}
      testID={props.testID}
      onPress={() => {
        if (props.onPress) props.onPress();
      }}
    >
      {props.children}
    </ShButton>
  );
}
