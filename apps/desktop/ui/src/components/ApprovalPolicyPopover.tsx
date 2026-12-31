import { effect, Scroll, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { APPROVAL_POLICY_OPTIONS } from "../lib/options";
import { approvalPolicyLabel } from "../ui/format";
import { ChoicePopover, OptionRow } from "../ui/choice";
import { Btn, Chip } from "../ui/primitives";
import { COLOR_MOTION_CLASS } from "../ui/motion";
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
    <ChoicePopover
      open={props.open()}
      onOpenChange={(open) => {
        if (props.disabled && open) return;
        props.setOpen(open);
      }}
      placement="top"
      align="start"
      width={320}
      listMaxHeight={232}
      title={t("chat.approvalPolicyLabel")}
      footer={
        <If when={!!props.state}>
          <View class="flex-col gap-1.5 min-w-0">
            <View class="flex-row items-center justify-between gap-2">
              <Text class="text-xs text-muted-foreground flex-1 truncate">{t("chat.rememberedApprovals")}</Text>
              <If when={ruleCount() > 0}>
                <Btn
                  variant="pill"
                  onPress={() => props.state && void props.state.clearApprovalRules()}
                  testID="approval-rules-clear"
                >
                  <Text class="text-xs text-danger">{t("action.clearMemory")}</Text>
                </Btn>
              </If>
            </View>
            <If when={ruleCount() === 0}>
              <Text class="text-xs text-muted-foreground" style={{ width: "100%" }}>{t("chat.alwaysAllowHint")}</Text>
            </If>
            <If when={ruleCount() > 0}>
              <Scroll class="w-full" style={{ maxHeight: 72 }}>
                <View class="flex-row flex-wrap gap-1">
                  <Each of={rules().commandPrefixes} key={(r) => "cmd:" + r}>
                    {(rule) => <Chip label={t("common.command") + " " + rule()} tone="accent" />}
                  </Each>
                  <Each of={rules().actions} key={(r) => "act:" + r}>
                    {(rule) => <Chip label={rule()} />}
                  </Each>
                </View>
              </Scroll>
            </If>
          </View>
        </If>
      }
      footerNote={t("chat.chatOnlyNote")}
      trigger={
        <View
          class={"flex-row items-center gap-1.5 rounded-lg px-2 h-7 " + policyTone(props.value) + (props.disabled ? " opacity-50" : " hover:bg-surface " + COLOR_MOTION_CLASS)}
          role="button"
          accessibilityLabel={t("settings.approvalPolicyLabel", { label: approvalPolicyLabel(props.value) })}
          testID={props.testID || "approval-policy-trigger"}
          style={{ flexShrink: 0 }}
        >
          <Icon name="shield-check" size={12} />
          <Text class="text-xs text-muted-foreground">{t("common.approval")}</Text>
          <Text class={"text-xs font-medium " + policyTone(props.value)}>{policyShort(props.value)}</Text>
          <Icon name="chevron-down" size={11} />
        </View>
      }
    >
      <Each of={APPROVAL_POLICY_OPTIONS} key={(o) => o.value}>
        {(option) => (
          <OptionRow
            title={t(option().label)}
            description={t(option().description)}
            selected={props.value === option().value}
            testID={"approval-policy-option-" + option().value}
            onPress={() => pick(option().value)}
          />
        )}
      </Each>
    </ChoicePopover>
  );
}
