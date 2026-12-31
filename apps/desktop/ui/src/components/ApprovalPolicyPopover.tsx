import { effect, Text, View } from "nsh";
import { Popover } from "../ui/overlays";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { APPROVAL_POLICY_OPTIONS } from "../lib/options";
import { approvalPolicyLabel } from "../ui/format";
import { Btn, Chip } from "../ui/primitives";
import { CONTROL_MOTION_CLASS } from "../ui/motion";
import { t } from "../i18n";

function policyTone(policy: string): string {
  if (policy === "ask") return "text-warning";
  if (policy === "readonly") return "text-danger";
  return "text-muted-foreground";
}

function policyShort(policy: string): string {
  if (policy === "ask") return t("settings.approval.askEveryTime");
  if (policy === "readonly") return t("common.readOnlyTitle");
  return t("action.autoAllow");
}

/** Clickable, conversation-scoped approval policy chip used in the composer and team setup. */
export function ApprovalPolicyPopover(props: {
  state?: AppState;
  value: string;
  onChange: (value: string) => void;
  open: () => boolean;
  setOpen: (v: boolean) => void;
  disabled?: boolean;
  testID?: string;
}) {
  const rules = () => (props.state ? props.state.approvalRules() : { commandPrefixes: [], actions: [] });
  const ruleCount = () => rules().commandPrefixes.length + rules().actions.length;
  const pick = (value: string) => {
    if (props.disabled) return;
    props.setOpen(false);
    if (value !== props.value) props.onChange(value);
  };
  effect(() => {
    if (!props.disabled || !props.open()) return;
    const timer = setTimeout(() => {
      if (props.disabled && props.open()) props.setOpen(false);
    }, 0);
    return () => clearTimeout(timer);
  });
  effect(() => {
    if (props.open() && props.state) void props.state.loadApprovalRules();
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
      popupStyle={{ boxShadow: "0 8px 24px rgba(16,24,40,0.14), 0 2px 6px rgba(16,24,40,0.06)" }}
      trigger={
        <View
          class={
            "flex-row items-center gap-1 h-[28px] rounded-[8px] px-[5px] " + (props.disabled ? "" : CONTROL_MOTION_CLASS + " ") +
            (props.disabled
              ? "opacity-55 "
              : "hover:bg-surface hover:shadow-[0_1px_2px_rgba(16,24,40,0.06)] ") +
            policyTone(props.value)
          }
          role="button"
          accessibilityLabel={t("settings.approvalPolicyLabel", { label: approvalPolicyLabel(props.value) })}
          testID={props.testID || "approval-policy-trigger"}
          style={{ flexShrink: 0 }}
        >
          <Icon name="shield-check" size={12} />
          <Text class="text-[10.5px] text-faint">{t("common.approval")}</Text>
          <Text class="text-[11.5px] whitespace-nowrap" style={{ fontWeight: 600 }}>
            {policyShort(props.value)}
          </Text>
          <Icon name="chevron-down" size={11} />
        </View>
      }
    >
      <View class="flex-col" style={{ width: 280 }}>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 10.5, fontWeight: 600 }}>
          {t("chat.approvalPolicyLabel")}
        </Text>
        <Each of={APPROVAL_POLICY_OPTIONS} key={(o) => o.value}>
          {(option) => (
            <Btn
              variant="item"
              active={props.value === option().value}
              onPress={() => pick(option().value)}
              testID={"approval-policy-option-" + option().value}
            >
              <View class="flex-col flex-1" style={{ minWidth: 0 }}>
                <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{t(option().label)}</Text>
                <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t(option().description)}</Text>
              </View>
              <If when={props.value === option().value}>
                <View class="text-accent">
                  <Icon name="check" size={13} />
                </View>
              </If>
            </Btn>
          )}
        </Each>
        <Text class="text-[10.5px] text-faint px-2 pt-1 pb-0.5" style={{ lineHeight: 15 }}>
          {t("chat.chatOnlyNote")}
        </Text>
        <If when={!!props.state}>
          <View class="flex-col gap-1 border-t border-border mt-1 pt-1.5 px-2 pb-1">
            <View class="flex-row items-center gap-2">
              <Text class="text-[10.5px] text-faint flex-1">{t("chat.rememberedApprovals")}</Text>
              <If when={ruleCount() > 0}>
                <Btn
                  variant="pill"
                  onPress={() => props.state && void props.state.clearApprovalRules()}
                  testID="approval-rules-clear"
                >
                  <Text class="text-[11px] text-danger" style={{ fontWeight: 550 }}>{t("action.clearMemory")}</Text>
                </Btn>
              </If>
            </View>
            <If when={ruleCount() === 0}>
              <Text class="text-[10.5px] text-faint" style={{ lineHeight: 15 }}>
                {t("chat.alwaysAllowHint")}
              </Text>
            </If>
            <View class="flex-row flex-wrap gap-1">
              <Each of={rules().commandPrefixes} key={(r) => "cmd:" + r}>
                {(rule) => <Chip label={t("common.command") + " " + rule()} tone="accent" />}
              </Each>
              <Each of={rules().actions} key={(r) => "act:" + r}>
                {(rule) => <Chip label={rule()} />}
              </Each>
            </View>
          </View>
        </If>
      </View>
    </Popover>
  );
}
