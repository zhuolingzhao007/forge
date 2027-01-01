import type { JSX } from "nsh";
import { Scroll, Text, View } from "nsh";
import { Icon } from "ui-native";
import { Btn, Chip, IconBtn } from "../../ui/primitives";
import { t } from "../../i18n";

export function SettingsPage(props: {
  title: string;
  description: string;
  saving?: boolean;
  error?: string;
  onDismissError?: () => void;
  children?: JSX.Element;
}) {
  return (
    <View class="flex-1 flex-col bg-surface" style={{ minHeight: 0, minWidth: 0 }}>
      <View class="flex-row items-start gap-3 px-6 pt-5 pb-3" style={{ flexShrink: 0 }}>
        <View class="flex-1 flex-col gap-[2px]" style={{ minWidth: 0 }}>
          <Text class="text-[16px] text-foreground" style={{ fontWeight: 650 }}>{props.title}</Text>
          <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>{props.description}</Text>
        </View>
        <If when={props.saving === true}>
          <View class="flex-row items-center gap-1.5 pt-[3px]" style={{ flexShrink: 0 }}>
            <View class="animate-spin text-accent motion-reduce:animate-none">
              <Icon name="loader-circle" size={12} />
            </View>
            <Text class="text-[11.5px] text-muted-foreground">{t("status.savingTitle")}</Text>
          </View>
        </If>
      </View>
      <Scroll class="flex-1" style={{ minHeight: 0 }} fadingEdgeLength={{ end: 12 }}>
        <View class="flex-col gap-5 px-6 pb-6">
          <If when={!!props.error && props.error !== ""}>
            <InlineAlert tone="danger" text={props.error || ""} onDismiss={props.onDismissError} testID="settings-save-error" />
          </If>
          {props.children}
        </View>
      </Scroll>
    </View>
  );
}

export function GroupSection(props: {
  title?: string;
  icon?: string;
  action?: JSX.Element;
  footnote?: string;
  children?: JSX.Element;
}) {
  return (
    <View class="flex-col gap-2">
      <If when={!!props.title && props.title !== ""}>
        <View class="flex-row items-center justify-between gap-2" style={{ minHeight: 24 }}>
          <View class="flex-row items-center gap-1.5">
            <If when={!!props.icon && props.icon !== ""}>
              <View class="text-muted-foreground">
                <Icon name={props.icon || ""} size={13} />
              </View>
            </If>
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>{props.title || ""}</Text>
          </View>
          {props.action}
        </View>
      </If>
      <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
        {props.children}
      </View>
      <If when={!!props.footnote && props.footnote !== ""}>
        <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>{props.footnote || ""}</Text>
      </If>
    </View>
  );
}

export function SettingRow(props: {
  label: string;
  description?: string;
  divided?: boolean;
  children?: JSX.Element;
}) {
  return (
    <View
      class={"flex-row flex-wrap items-center justify-between gap-4 px-4 py-3 min-w-0" + (props.divided ? " border-t border-border" : "")}
    >
      <View class="flex-1 flex-col gap-0.5 min-w-0" style={{ minWidth: 200 }}>
        <Text class="text-sm text-foreground font-medium" style={{ width: "100%" }}>{props.label}</Text>
        <If when={!!props.description && props.description !== ""}>
          <Text class="text-xs text-muted-foreground leading-4" style={{ width: "100%" }}>{props.description || ""}</Text>
        </If>
      </View>
      <View class="flex-row flex-wrap items-center justify-end gap-2 min-w-0" style={{ flexShrink: 1, maxWidth: "100%" }}>
        {props.children}
      </View>
    </View>
  );
}

export function InlineAlert(props: {
  tone?: "danger" | "warning" | "success";
  text?: string;
  children?: JSX.Element;
  onDismiss?: () => void;
  testID?: string;
}) {
  const tone = () => props.tone || "danger";
  const textClass = () => (tone() === "success" ? "text-success" : tone() === "warning" ? "text-warning" : "text-danger");
  const box = () => {
    if (tone() === "success") return "bg-success-weak border-transparent text-success";
    if (tone() === "warning") return "bg-warning-weak border-warning text-warning";
    return "bg-danger-weak border-danger text-danger";
  };
  return (
    <View class={"flex-row items-start gap-2 rounded-[8px] border px-3 py-2.5 " + box()} testID={props.testID}>
      <View class={textClass() + " mt-[2px]"} style={{ flexShrink: 0 }}>
        <Icon name={tone() === "success" ? "circle-check" : "circle-alert"} size={13} />
      </View>
      <View class="flex-1 flex-col gap-1.5" style={{ minWidth: 0 }}>
        <If when={!!props.text && props.text !== ""}>
          <Text class={"text-[12px] " + textClass()} style={{ lineHeight: 17 }}>{props.text || ""}</Text>
        </If>
        {props.children}
      </View>
      <If when={!!props.onDismiss}>
        <IconBtn name="x" label={t("action.dismissNotification")} size={12} variant="icon-sm" onPress={() => props.onDismiss && props.onDismiss()} testID="settings-alert-dismiss" />
      </If>
    </View>
  );
}

/** Neutral inline strip for store-level action notices inside Settings sections. */
export function InlineNotice(props: { message: () => string }) {
  return (
    <If when={props.message() !== ""}>
      <View class="flex-row items-center gap-2 rounded-[8px] border border-border bg-surface-2 px-3 py-2">
        <View class="text-muted-foreground" style={{ flexShrink: 0 }}>
          <Icon name="circle-alert" size={12} />
        </View>
        <Text class="text-[12px] text-muted-foreground flex-1" style={{ lineHeight: 17 }}>{props.message()}</Text>
      </View>
    </If>
  );
}

export function InlineConfirm(props: {
  prompt: string;
  confirmLabel?: string;
  busy?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
  testIDPrefix?: string;
}) {
  return (
    <View class="flex-row items-center flex-wrap gap-2 rounded-lg bg-danger-weak px-3 py-2 min-w-0">
      <Text class="text-xs text-danger flex-1 min-w-0" style={{ width: "100%" }}>{props.prompt}</Text>
      <Btn onPress={props.onCancel} disabled={props.busy} testID={props.testIDPrefix ? props.testIDPrefix + "-cancel" : undefined}>
        <Text class="text-xs text-foreground">{t("action.cancel")}</Text>
      </Btn>
      <Btn variant="danger" onPress={props.onConfirm} disabled={props.busy} testID={props.testIDPrefix ? props.testIDPrefix + "-confirm" : undefined}>
        <Text class="text-xs text-primary-foreground">{props.busy ? t("status.workingLabel") : props.confirmLabel || t("action.confirm")}</Text>
      </Btn>
    </View>
  );
}

export function PathRow(props: {
  label: string;
  path: () => string;
  badge?: () => string;
  onOpen?: () => void;
  openLabel?: string;
  openTestID?: string;
}) {
  return (
    <View class="flex-row items-center gap-3 px-3.5 py-2.5" style={{ minHeight: 50 }}>
      <View style={{ width: 128, flexShrink: 0 }}>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 550 }}>{props.label}</Text>
      </View>
      <View class="flex-row items-center gap-2 flex-1" style={{ minWidth: 0 }}>
        <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate" style={{ minWidth: 0 }}>{props.path() || "—"}</Text>
        <If when={!!props.badge && props.badge() !== ""}>
          <Chip label={props.badge ? props.badge() : ""} />
        </If>
      </View>
      <If when={!!props.onOpen}>
        <Btn variant="pill" onPress={() => props.onOpen && props.onOpen()} testID={props.openTestID}>
          <Icon name="folder-open" size={12} />
          <Text class="text-[11.5px] text-foreground">{props.openLabel || t("action.revealInFinder")}</Text>
        </Btn>
      </If>
    </View>
  );
}

export function ShortcutRow(props: { label: string; keys: string[]; divided?: boolean }) {
  return (
    <View
      class={"flex-row items-center justify-between px-3.5 py-2" + (props.divided ? " border-t border-border" : "")}
      style={{ minHeight: 40 }}
    >
      <Text class="text-[12.5px] text-foreground">{props.label}</Text>
      <View class="flex-row items-center gap-1">
        <Each of={props.keys} key="index">
          {(key, i) => (
            <View class="flex-row items-center gap-1">
              <If when={i() > 0}>
                <Text class="text-[11px] text-faint">+</Text>
              </If>
              <View class="rounded-[5px] border border-border-strong bg-surface px-1.5 py-[1px]">
                <Text class="font-mono text-[11px] text-foreground">{key()}</Text>
              </View>
            </View>
          )}
        </Each>
      </View>
    </View>
  );
}
