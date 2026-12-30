import { Scroll, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Icon } from "ui-native";
import { Disclosure } from "./Disclosure";
import { SwitchView } from "./MotionView";
import { FADE_IN } from "./motion";

/** Standard page root: fills the workbench column and lets children scroll. */
export function PageView(props: { children?: JSX.Element }) {
  return (
    <View class="flex-1 flex-col bg-background" style={{ minWidth: 0, minHeight: 0 }}>
      {props.children}
    </View>
  );
}

/** 44px header bar shared by every workbench page. */
export function PageHeader(props: { title?: string; sub?: string; children?: JSX.Element }) {
  return (
    <View class="flex-row items-center gap-2 border-b border-border bg-surface px-4" style={{ height: 44, flexShrink: 0 }}>
      <If when={props.title !== undefined}>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>{props.title || ""}</Text>
      </If>
      <If when={!!props.sub && props.sub !== ""}>
        <Text class="text-[11.5px] text-muted-foreground">{props.sub || ""}</Text>
      </If>
      {props.children}
    </View>
  );
}

/** Notice strip shown under a page header while the store holds a message. */
export function NoticeBar(props: { message: () => string }) {
  return (
    <Disclosure open={props.message() !== ""}>
      <SwitchView identity={props.message()} preset={FADE_IN} class="flex-row items-center gap-1.5 border-b border-border bg-surface-2 px-4 py-1.5">
        <View class="text-muted-foreground">
          <Icon name="circle-alert" size={12} />
        </View>
        <Text class="text-[11.5px] text-muted-foreground">{props.message()}</Text>
      </SwitchView>
    </Disclosure>
  );
}

/** Centered content column (820px by default) used inside scrollable pages. */
export function PageContent(props: { maxWidth?: number; gap?: number; selectable?: boolean; children?: JSX.Element }) {
  return (
    <View
      selectable={props.selectable}
      class="flex-col"
      style={{
        width: "100%",
        maxWidth: props.maxWidth ?? 820,
        alignSelf: "center",
        gap: props.gap ?? 16,
        paddingLeft: 16,
        paddingRight: 16,
        paddingTop: 20,
        paddingBottom: 24,
      }}
    >
      {props.children}
    </View>
  );
}

export function PageScroll(props: { maxWidth?: number; gap?: number; children?: JSX.Element }) {
  return (
    <Scroll class="flex-1" style={{ minHeight: 0 }}>
      <PageContent maxWidth={props.maxWidth} gap={props.gap}>{props.children}</PageContent>
    </Scroll>
  );
}
