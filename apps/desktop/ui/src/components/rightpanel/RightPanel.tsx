import { Scroll, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Icon } from "ui-native";
import { IconBtn } from "../../ui/primitives";

export type RightPanelTab = {
  id: string;
  label: string;
  icon?: string;
  testID?: string;
};

/**
 * Shared shell for the page-scoped right-hand panels: fixed width, a header
 * with either segmented tabs or a title/subtitle, a close button, and a
 * scrollable body. Hidden on narrow windows.
 */
export function RightPanel(props: {
  title?: string;
  subtitle?: () => string;
  tabs?: RightPanelTab[];
  activeTab?: () => string;
  onTab?: (id: string) => void;
  onClose?: () => void;
  closeTestID?: string;
  width?: number;
  testID?: string;
  children?: JSX.Element;
}) {
  return (
    <View
      class="flex-col border-l border-border bg-surface max-[1100px]:hidden"
      style={{ width: props.width ?? 328, flexShrink: 0, minHeight: 0 }}
      testID={props.testID}
    >
      <View class="flex-row items-center gap-1 border-b border-border px-2.5 py-2" style={{ flexShrink: 0 }}>
        <If when={!!props.tabs && props.tabs!.length > 0}>
          <Each of={props.tabs || []} key={(tab) => tab.id}>
            {(tab) => (
              <View
                class={
                  "flex-1 flex-row items-center justify-center gap-1.5 h-[28px] rounded-[7px] transition duration-150 " +
                  (props.activeTab && props.activeTab() === tab().id ? "bg-accent-weak" : "hover:bg-surface-2")
                }
                role="button"
                accessibilityLabel={tab().label}
                onPress={() => {
                  if (props.onTab) props.onTab(tab().id);
                }}
                testID={tab().testID}
              >
                <If when={!!tab().icon}>
                  <Icon name={tab().icon || "folder"} size={13} />
                </If>
                <Text
                  class={(props.activeTab && props.activeTab() === tab().id ? "text-accent" : "text-muted-foreground") + " text-[12px]"}
                  style={{ fontWeight: props.activeTab && props.activeTab() === tab().id ? 600 : 500 }}
                >
                  {tab().label}
                </Text>
              </View>
            )}
          </Each>
        </If>
        <If when={!props.tabs || props.tabs!.length === 0}>
          <Text class="flex-1 text-[12.5px] text-foreground truncate" style={{ fontWeight: 600 }}>
            {props.title || ""}
          </Text>
          <If when={!!props.subtitle}>
            <Text class="text-[11px] text-faint truncate" style={{ maxWidth: 120 }}>
              {props.subtitle ? props.subtitle() : ""}
            </Text>
          </If>
        </If>
        <If when={!!props.onClose}>
          <IconBtn
            name="x"
            label="关闭右侧面板"
            size={13}
            variant="icon-sm"
            onPress={() => {
              if (props.onClose) props.onClose();
            }}
            testID={props.closeTestID || "right-panel-close"}
          />
        </If>
      </View>
      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        {props.children}
      </Scroll>
    </View>
  );
}

/** Small uppercase section heading used inside right panels. */
export function PanelSection(props: { title: string; extra?: () => string; children?: JSX.Element }) {
  return (
    <View class="flex-col border-t border-border px-3.5 py-2.5">
      <View class="flex-row items-center gap-1.5 mb-2">
        <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
          {props.title}
        </Text>
        <If when={!!props.extra}>
          <Text class="text-faint" style={{ fontSize: 11 }}>{props.extra ? props.extra() : ""}</Text>
        </If>
      </View>
      {props.children}
    </View>
  );
}
