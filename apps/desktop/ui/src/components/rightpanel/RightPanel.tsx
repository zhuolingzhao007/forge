import { Scroll, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Icon } from "ui-native";
import { IconBtn } from "../../ui/primitives";
import { SelectionTab, SelectionTabs } from "../../ui/SelectionTabs";
import { SwitchView } from "../../ui/MotionView";
import { DETAIL_IN } from "../../ui/motion";
import { t } from "../../i18n";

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
  /** Set false when the child hosts its own Scroll to avoid nested scroll containers. */
  scrollable?: boolean;
  testID?: string;
  children?: JSX.Element;
}) {
  return (
    <View
      class="flex-col border-l border-border bg-surface max-[1100px]:hidden"
      style={{ width: props.width ?? 328, flexShrink: 0, minHeight: 0 }}
      testID={props.testID}
    >
      <View class="flex-row items-center gap-2 border-b border-border px-2.5" style={{ height: 44, flexShrink: 0 }}>
        <If when={!!props.tabs && props.tabs!.length > 0}>
          <SelectionTabs orientation="horizontal" accessibilityLabel={t("common.rightPanelSections")} class="flex-1 items-center gap-0.5 rounded-[9px] border border-border bg-surface-2 p-[2px]">
            <Each of={props.tabs || []} key={(tab) => tab.id}>
              {(tab) => {
                const active = () => !!(props.activeTab && props.activeTab() === tab().id);
                return (
                  <SelectionTab
                    selected={active()}
                    class={
                      "flex-1 justify-center h-[26px] " +
                      (active()
                        ? "text-foreground"
                        : "text-muted-foreground hover:text-foreground")
                    }
                    style={active() ? { boxShadow: "0 1px 2px rgba(16,24,40,0.08)" } : undefined}
                    accessibilityLabel={tab().label}
                    onPress={() => {
                      if (props.onTab) props.onTab(tab().id);
                    }}
                    testID={tab().testID}
                  >
                    <If when={!!tab().icon}>
                      <View class={active() ? "text-accent" : "text-muted-foreground"}>
                        <Icon name={tab().icon || "folder"} size={12} />
                      </View>
                    </If>
                    <Text
                      class={(active() ? "text-foreground" : "text-muted-foreground") + " text-[12px]"}
                      style={{ fontWeight: active() ? 600 : 500 }}
                    >
                      {tab().label}
                    </Text>
                  </SelectionTab>
                );
              }}
            </Each>
          </SelectionTabs>
        </If>
        <If when={!props.tabs || props.tabs!.length === 0}>
          <Text class="flex-1 text-[12.5px] text-foreground truncate" style={{ fontWeight: 600 }}>
            {props.title ? props.title : ""}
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
            label={t("action.closeRightPanel")}
            size={13}
            variant="icon-sm"
            onPress={() => {
              if (props.onClose) props.onClose();
            }}
            testID={props.closeTestID || "right-panel-close"}
          />
        </If>
      </View>
      <If when={props.scrollable !== false} else={
        <View class="flex-1 flex-col min-h-0" style={{ minHeight: 0 }}>
          <SwitchView identity={props.activeTab?.() ?? "content"} preset={DETAIL_IN} class="flex-1 flex-col" style={{ minHeight: 0 }} testID={props.testID ? props.testID + "-content" : undefined}>
            {props.children}
          </SwitchView>
        </View>
      }>
        <Scroll class="flex-1" style={{ minHeight: 0 }}>
          <SwitchView identity={props.activeTab?.() ?? "content"} preset={DETAIL_IN} testID={props.testID ? props.testID + "-content" : undefined}>
            {props.children}
          </SwitchView>
        </Scroll>
      </If>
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
