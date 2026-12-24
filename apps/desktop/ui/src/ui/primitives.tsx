import type { JSX, ViewStyle } from "nsh";
import { Text, token, View } from "nsh";
import { Button, Radio, RadioGroup, Select, Switch as BaseSwitch } from "nsh/base";
import { Icon } from "ui-native";

export const inputClass =
  "rounded-[8px] border border-border-strong bg-surface px-2.5 text-[13px] text-foreground placeholder:text-faint focus:border-primary";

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

export function Btn(props: {
  variant?: BtnVariant;
  active?: boolean;
  disabled?: boolean;
  onPress?: () => void;
  accessibilityLabel?: string;
  testID?: string;
  style?: ViewStyle;
  class?: string;
  children?: JSX.Element;
}) {
  const classes = () => {
    const base = "flex-row items-center justify-center gap-1.5 transition duration-150 active:scale-[0.98] disabled:opacity-40";
    switch (props.variant || "default") {
      case "primary":
        return base + " rounded-[8px] border border-transparent bg-primary px-3 py-[7px] text-primary-foreground hover:opacity-90";
      case "pill":
        return (
          base +
          " h-[30px] rounded-[8px] border px-2.5 " +
          (props.active
            ? "border-primary bg-accent-weak text-accent"
            : "border-border bg-surface text-foreground hover:border-border-strong hover:bg-surface-2")
        );
      case "icon":
        return base + " h-[30px] w-[30px] rounded-[8px] text-muted-foreground hover:bg-surface-2 hover:text-foreground";
      case "icon-sm":
        return base + " h-[24px] w-[24px] rounded-[6px] text-muted-foreground hover:bg-surface-2 hover:text-foreground";
      case "icon-danger":
        return base + " h-[24px] w-[24px] rounded-[6px] text-faint hover:bg-danger-weak hover:text-danger";
      case "nav":
        return (
          "flex-row items-center gap-[9px] rounded-[7px] px-[9px] py-[7px] transition duration-150 active:scale-[0.98] " +
          (props.active ? "bg-accent-weak text-accent" : "text-muted-foreground hover:bg-surface hover:text-foreground")
        );
      case "item":
        return (
          "flex-row items-center gap-2 w-full rounded-[7px] px-2 py-[7px] text-left transition duration-150 " +
          (props.active ? "bg-accent-weak text-accent" : "text-foreground hover:bg-surface-2")
        );
      case "suggest":
        return base + " rounded-[8px] border border-border bg-surface px-[11px] py-[7px] text-foreground hover:border-border-strong hover:bg-surface-2";
      case "send":
        return base + " h-[30px] w-[30px] rounded-[8px] bg-primary text-primary-foreground hover:opacity-90";
      case "stop":
        return base + " h-[30px] w-[30px] rounded-[8px] bg-danger text-primary-foreground hover:opacity-90";
      case "danger":
        return base + " rounded-[8px] border border-transparent bg-danger px-3 py-[7px] text-primary-foreground hover:opacity-90";
      default:
        return base + " rounded-[8px] border border-border bg-surface px-3 py-[7px] text-foreground hover:border-border-strong hover:bg-surface-2";
    }
  };
  return (
    <Button
      class={classes() + (props.class ? " " + props.class : "")}
      style={props.style}
      disabled={props.disabled}
      accessibilityLabel={props.accessibilityLabel}
      testID={props.testID}
      onPress={() => {
        if (props.onPress) props.onPress();
      }}
    >
      {props.children}
    </Button>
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
      <Icon name={props.name} size={props.size ?? 16} />
    </Btn>
  );
}

export function Chip(props: {
  label?: string;
  tone?: "default" | "success" | "accent" | "warning" | "danger";
}) {
  const box = () => {
    switch (props.tone) {
      case "success": return "bg-success-weak";
      case "accent": return "bg-accent-weak";
      case "warning": return "bg-warning-weak";
      case "danger": return "bg-danger-weak";
      default: return "border border-border bg-surface-2";
    }
  };
  const text = () => {
    switch (props.tone) {
      case "success": return "text-success";
      case "accent": return "text-accent";
      case "warning": return "text-warning";
      case "danger": return "text-danger";
      default: return "text-muted-foreground";
    }
  };
  return (
    <View class={box() + " rounded-full px-[7px] py-[2px]"} style={{ flexShrink: 0 }}>
      <Text class={text() + " text-[11px] whitespace-nowrap"}>{props.label || ""}</Text>
    </View>
  );
}

export function StatusDot(props: { status: string }) {
  const cls = () => {
    const s = props.status;
    if (s === "completed") return "bg-success";
    if (s === "failed") return "bg-danger";
    if (["executing", "running", "verifying", "exploring", "planning", "integrating", "reviewing"].includes(s)) {
      return "bg-primary animate-pulse";
    }
    if (["cancelled", "paused", "recovering", "waiting_approval", "created"].includes(s)) return "bg-warning";
    return "bg-faint";
  };
  return <View class={cls() + " rounded-full"} style={{ width: 6, height: 6, flexShrink: 0 }} />;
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
      searchPlaceholder={props.searchPlaceholder}
      searchAccessibilityLabel={props.searchable ? `${props.accessibilityLabel}搜索` : undefined}
      searchTestID={props.searchTestID}
      searchClass={inputClass + " text-[12.5px]"}
      searchStyle={{ height: 32, marginBottom: 6 }}
      groupClass="px-2 pt-1.5 pb-1 text-[11px] text-muted-foreground"
      listStyle={{ maxHeight: 280 }}
      popupStyle={props.searchable ? { minWidth: 320 } : undefined}
      empty={
        props.searchable ? (
          <View class="px-3 py-3">
            <Text class="text-[12px] text-muted-foreground">没有匹配的选项</Text>
          </View>
        ) : undefined
      }
      popupClass="bg-surface border border-border rounded-[10px] p-1.5"
      itemClass="rounded-[7px] px-2.5 py-1.5 text-[12.5px] text-foreground focus:bg-surface-2 selected:bg-accent-weak selected:text-accent"
      style={{ width: "100%" }}
      trigger={
        <View class="flex-row items-center justify-between gap-2 rounded-[8px] border border-border-strong bg-surface px-2.5 py-2">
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
    <Button
      class={
        "flex-1 flex-row items-center gap-2.5 rounded-[10px] border px-2.5 py-2.5 text-left transition duration-150 active:scale-[0.99] " +
        (active() ? "border-primary bg-accent-weak" : "border-border-strong bg-surface hover:border-primary")
      }
      accessibilityLabel={props.title}
      testID={props.testID}
      onPress={() => props.onPress()}
    >
      <View
        class={
          "items-center justify-center rounded-[8px] border " +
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
      <If when={active()}>
        <View class="text-accent">
          <Icon name="check" size={15} />
        </View>
      </If>
    </Button>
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
      trackClass="w-10 h-5 rounded-full bg-border-strong p-0.5 transition-colors duration-150 checked:bg-primary disabled:opacity-40 motion-reduce:transition-none"
      thumbClass="size-4 rounded-full bg-surface shadow-sm transition-transform duration-150 checked:translate-x-5 motion-reduce:transition-none"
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
              class="flex-row items-start justify-start gap-2.5 w-full rounded-[8px] px-3.5 py-2.5 transition-colors duration-150 hover:bg-surface-2 motion-reduce:transition-none"
            >
              <View
                class="rounded-full items-center justify-center"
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
                  class="rounded-full"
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
            class="rounded-[6px] px-2.5 py-1 transition-colors duration-150 motion-reduce:transition-none"
            style={{ backgroundColor: props.value === o().value ? token("accent-weak") : token("surface-2") }}
          >
            <Text
              class="text-[12px]"
              style={{
                color: props.value === o().value ? token("accent") : token("muted-foreground"),
                fontWeight: props.value === o().value ? 550 : 400,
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
    <Button
      class={
        "flex-col items-start justify-start w-full px-3 py-2.5 text-left transition-colors duration-150 motion-reduce:transition-none " +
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
    </Button>
  );
}
