import { Scroll, signal, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Icon } from "ui-native";
import { Popover } from "./overlays";
import { COLOR_MOTION_CLASS } from "./motion";

const POPUP_SHADOW = "0 8px 24px rgba(16,24,40,0.14), 0 2px 6px rgba(16,24,40,0.06)";

/** Multi-line safe option row. Never wrap multi-line text in Btn (ShButton imposes a fixed h-* size). */
export function OptionRow(props: {
  title: string;
  description?: string;
  meta?: string;
  badge?: string;
  titleTrailing?: JSX.Element;
  icon?: string;
  selected?: boolean;
  showCheck?: boolean;
  truncateDescription?: boolean;
  disabled?: boolean;
  testID?: string;
  onPress: () => void;
}) {
  const selected = () => !!props.selected;
  return (
    <View
      class={
        "w-full flex-row items-center gap-2 rounded-lg px-2.5 py-2 " + COLOR_MOTION_CLASS + " " +
        (selected() ? "bg-accent-weak" : "hover:bg-surface-2") +
        (props.disabled ? " opacity-50" : "")
      }
      role="button"
      accessibilityLabel={props.title}
      accessibilityState={{ disabled: props.disabled, selected: props.selected }}
      testID={props.testID}
      onPress={() => {
        if (!props.disabled) props.onPress();
      }}
      style={{ minWidth: 0 }}
    >
      <If when={props.showCheck !== false}>
        <View class="w-4 shrink-0 items-center justify-center text-accent">
          <If when={selected()}>
            <Icon name="check" size={13} />
          </If>
        </View>
      </If>
      <If when={!!props.icon}>
        <View class="w-4 shrink-0 items-center justify-center text-muted-foreground">
          <Icon name={props.icon || "circle"} size={14} />
        </View>
      </If>
      <View class="flex-1 min-w-0 flex-col gap-0.5">
        <View class="flex-row items-center gap-1.5 min-w-0">
          <Text class={"flex-1 text-xs font-medium truncate " + (selected() ? "text-accent" : "text-foreground")}>
            {props.title}
          </Text>
          <If when={!!props.badge}>
            <View class="rounded-md bg-accent-weak px-1.5 py-0.5 shrink-0">
              <Text class="text-xs text-accent">{props.badge || ""}</Text>
            </View>
          </If>
          {props.titleTrailing}
        </View>
        <If when={props.description !== undefined && props.description !== ""}>
          <Text
            class={"text-xs text-muted-foreground leading-4" + (props.truncateDescription ? " truncate" : "")}
            style={{ width: "100%" }}
          >
            {props.description || ""}
          </Text>
        </If>
      </View>
      <If when={props.meta !== undefined && props.meta !== ""}>
        <Text class="text-xs text-muted-foreground shrink-0 ml-1 truncate" style={{ maxWidth: 96, overflow: "hidden" }}>
          {props.meta || ""}
        </Text>
      </If>
    </View>
  );
}

/** Shared popover shell: pinned header, height-bounded scrolling body, and pinned footer. */
export function ChoicePopover(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onOpen?: () => void;
  trigger: JSX.Element;
  placement?: "top" | "bottom";
  align?: "start" | "center" | "end";
  width?: number;
  listMaxHeight?: number;
  title?: string;
  headerMeta?: string;
  headerExtra?: JSX.Element;
  footer?: JSX.Element;
  footerNote?: string;
  children: JSX.Element;
}) {
  const roomHeight = signal<number | undefined>(undefined);
  const hasHeader = () => !!props.title || !!props.headerMeta || props.headerExtra !== undefined;
  const hasFooter = () => props.footer !== undefined || (!!props.footerNote && props.footerNote !== "");
  return (
    <Popover
      open={props.open}
      onOpenChange={(e) => props.onOpenChange(e.open)}
      onOpen={props.onOpen}
      placement={props.placement ?? "top"}
      align={props.align ?? "start"}
      offset={6}
      onPosition={(e) => {
        roomHeight.set(e.available.height);
      }}
      popupClass="bg-surface border border-border rounded-xl overflow-hidden"
      popupStyle={{ boxShadow: POPUP_SHADOW }}
      trigger={props.trigger}
    >
      <View testID="choice-popover" class="flex-col" style={{ width: props.width ?? 300, maxWidth: 560, maxHeight: roomHeight() ? Math.max(96, roomHeight()! - 4) : undefined, minHeight: 0 }}>
        <If when={hasHeader()}>
          <View class="flex-col gap-2 border-b border-border px-3 pt-2.5 pb-2.5 shrink-0">
            <If when={!!props.title || !!props.headerMeta}>
              <View class="flex-row items-center justify-between gap-2 min-w-0">
                <If when={!!props.title}>
                  <Text class="text-xs text-muted-foreground font-semibold">{props.title || ""}</Text>
                </If>
                <If when={!!props.headerMeta}>
                  <Text class="text-xs text-muted-foreground truncate" style={{ maxWidth: 180 }}>{props.headerMeta || ""}</Text>
                </If>
              </View>
            </If>
            {props.headerExtra}
          </View>
        </If>

        <Scroll testID="choice-popover-list" class="w-full shrink" style={{ maxHeight: props.listMaxHeight ?? 280, flexShrink: 1, minHeight: 0 }} contentStyle={{ width: "100%" }}>
          <View class="w-full flex-col gap-0.5 p-1.5">{props.children}</View>
        </Scroll>

        <If when={hasFooter()}>
          <View class="flex-col gap-1 border-t border-border px-3 py-2 shrink-0">
            {props.footer}
            <If when={!!props.footerNote}>
              <Text testID="choice-popover-footer-note" class="text-xs text-muted-foreground leading-4">{props.footerNote || ""}</Text>
            </If>
          </View>
        </If>
      </View>
    </Popover>
  );
}
