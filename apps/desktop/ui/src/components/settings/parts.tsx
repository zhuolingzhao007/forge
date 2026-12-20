import type { JSX } from "nsh";
import { Text, View } from "nsh";
import { Icon } from "ui-native";
import { Btn } from "../../ui/primitives";

export function Divider() {
  return <View class="bg-border" style={{ height: 1 }} />;
}

export function Section(props: { title: string; icon?: string; description?: string; children?: JSX.Element }) {
  return (
    <View class="flex-col gap-2.5">
      <View class="flex-row items-center gap-2">
        <If when={!!props.icon && props.icon !== ""}>
          <View class="text-muted-foreground">
            <Icon name={props.icon || ""} size={14} />
          </View>
        </If>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>{props.title}</Text>
      </View>
      <If when={!!props.description && props.description !== ""}>
        <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 18, marginTop: -4 }}>{props.description || ""}</Text>
      </If>
      {props.children}
    </View>
  );
}

export function InfoBox(props: { children?: JSX.Element }) {
  return (
    <View class="flex-row items-start gap-2 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
      <View class="text-muted-foreground" style={{ marginTop: 1 }}>
        <Icon name="shield-check" size={13} />
      </View>
      <View class="flex-1">{props.children}</View>
    </View>
  );
}

export function PathRow(props: { label: string; path: () => string; onOpen?: () => void; openTestID?: string }) {
  return (
    <View class="flex-col gap-[5px]">
      <Text class="text-[12px] text-muted-foreground" style={{ fontWeight: 550 }}>{props.label}</Text>
      <View class="flex-row items-center gap-2 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
        <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{props.path() || "—"}</Text>
        <If when={!!props.onOpen}>
          <Btn variant="pill" onPress={() => props.onOpen && props.onOpen()} testID={props.openTestID}>
            <Icon name="folder-open" size={12} />
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>在访达中打开</Text>
          </Btn>
        </If>
      </View>
    </View>
  );
}

export function ShortcutRow(props: { label: string; keys: string[][] }) {
  return (
    <View class="flex-row items-center justify-between">
      <Text class="text-[12px] text-muted-foreground">{props.label}</Text>
      <View class="flex-row items-center gap-1">
        <Each of={props.keys} key="index">
          {(combo, i) => (
            <View class="flex-row items-center gap-1">
              <If when={i() > 0}>
                <Text class="text-[11px] text-faint">+</Text>
              </If>
              <Each of={combo()} key="index">
                {(key) => (
                  <View class="rounded-[5px] border border-border-strong bg-surface px-1.5 py-[1px]">
                    <Text class="font-mono text-[11px] text-foreground">{key()}</Text>
                  </View>
                )}
              </Each>
            </View>
          )}
        </Each>
      </View>
    </View>
  );
}
