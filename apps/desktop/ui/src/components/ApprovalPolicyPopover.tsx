import { effect, Text, View } from "nsh";
import { Popover } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { APPROVAL_POLICY_OPTIONS } from "../lib/options";
import { approvalPolicyLabel } from "../ui/format";
import { Btn, Chip } from "../ui/primitives";

function policyTone(policy: string): string {
  if (policy === "ask") return "text-warning";
  if (policy === "readonly") return "text-danger";
  return "text-muted-foreground";
}

function policyShort(policy: string): string {
  if (policy === "ask") return "每次询问";
  if (policy === "readonly") return "只读";
  return "自动允许";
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
      popupClass="bg-surface border border-border rounded-[10px] p-1.5 transition duration-150"
      popupStartingClass="opacity-0 translate-y-1"
      popupEndingClass="opacity-0 translate-y-1"
      popupStyle={{ boxShadow: "0 8px 24px rgba(16,24,40,0.14), 0 2px 6px rgba(16,24,40,0.06)" }}
      trigger={
        <View
          class={
            "flex-row items-center gap-1 h-[28px] rounded-[8px] px-[5px] transition duration-150 " +
            (props.disabled
              ? "opacity-55 "
              : "active:scale-[0.98] hover:bg-surface hover:shadow-[0_1px_2px_rgba(16,24,40,0.06)] ") +
            policyTone(props.value)
          }
          role="button"
          accessibilityLabel={`审批策略：${approvalPolicyLabel(props.value)}，点击切换`}
          testID={props.testID || "approval-policy-trigger"}
        >
          <Icon name="shield-check" size={12} />
          <Text class="text-[10.5px] text-faint">审批</Text>
          <Text class="text-[11.5px] whitespace-nowrap" style={{ fontWeight: 600 }}>
            {policyShort(props.value)}
          </Text>
          <Icon name="chevron-down" size={11} />
        </View>
      }
    >
      <View class="flex-col" style={{ width: 280 }}>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 10.5, fontWeight: 600 }}>
          本次对话审批策略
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
                <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{option().label}</Text>
                <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{option().description}</Text>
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
          仅保存在当前对话，不影响其他对话或新任务。
        </Text>
        <If when={!!props.state}>
          <View class="flex-col gap-1 border-t border-border mt-1 pt-1.5 px-2 pb-1">
            <View class="flex-row items-center gap-2">
              <Text class="text-[10.5px] text-faint flex-1">本对话已记住的审批</Text>
              <If when={ruleCount() > 0}>
                <Btn
                  variant="pill"
                  onPress={() => props.state && void props.state.clearApprovalRules()}
                  testID="approval-rules-clear"
                >
                  <Text class="text-[11px] text-danger" style={{ fontWeight: 550 }}>清除记忆</Text>
                </Btn>
              </If>
            </View>
            <If when={ruleCount() === 0}>
              <Text class="text-[10.5px] text-faint" style={{ lineHeight: 15 }}>
                在审批卡片点「总是允许」可记住命令前缀或写入动作，本次对话后续同类操作自动通过。
              </Text>
            </If>
            <View class="flex-row flex-wrap gap-1">
              <Each of={rules().commandPrefixes} key={(r) => "cmd:" + r}>
                {(rule) => <Chip label={"命令 " + rule()} tone="accent" />}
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
