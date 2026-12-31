import { msgKey } from "../i18n";
import type { MessageKey } from "../i18n";
export type SelectOption = { value: string; title: MessageKey };

export const VERIFY_LEVELS = [
  {
    value: "L1",
    shortTitle: msgKey("verify.typeAndLint"),
    title: msgKey("verify.level1Label"),
    cap: "type-check、lint",
    desc: msgKey("verify.l1Desc"),
  },
  {
    value: "L2",
    shortTitle: msgKey("verify.lintAndTests"),
    title: msgKey("verify.l2Label"),
    cap: "type-check、lint、targeted-test、test",
    desc: msgKey("verify.l3DescAdds"),
  },
  {
    value: "L3",
    shortTitle: msgKey("verify.midTierDesc"),
    title: msgKey("verify.level3Desc"),
    cap: "type-check、lint、targeted-test、test",
    desc: msgKey("verify.l3DescSame"),
  },
  {
    value: "L4",
    shortTitle: msgKey("verify.integrationFormalLevel"),
    title: msgKey("verify.l4Label"),
    cap: "type-check、lint、test、integration-test、verify、model-check",
    desc: msgKey("verify.extendedChecksDesc"),
  },
  {
    value: "L5",
    shortTitle: msgKey("verify.highestGate"),
    title: msgKey("mission.l5DeliveryGate"),
    cap: "type-check、lint、test、integration-test、verify、model-check",
    desc: msgKey("verify.l5Desc"),
  },
];

export const THINKING_LEVELS = [
  { value: "off", title: msgKey("common.effortOff"), short: msgKey("settings.thinkingOff") },
  { value: "minimal", title: msgKey("common.effortMinimal"), short: msgKey("common.minimal") },
  { value: "low", title: msgKey("common.effortLow"), short: msgKey("common.low") },
  { value: "medium", title: msgKey("settings.mediumDefault"), short: msgKey("common.medium") },
  { value: "high", title: msgKey("common.effortHigh"), short: msgKey("common.high") },
  { value: "xhigh", title: msgKey("settings.models.maxEffortLabel"), short: msgKey("common.max") },
];

export const THINKING_LEVEL_OPTIONS: SelectOption[] = THINKING_LEVELS.map(({ value, title }) => ({ value, title }));

export type ApprovalPolicyOption = {
  value: string;
  label: MessageKey;
  description: MessageKey;
};

export const APPROVAL_POLICY_OPTIONS: ApprovalPolicyOption[] = [
  { value: "allow", label: msgKey("settings.autoAllowProjectWrites"), description: msgKey("chat.autoApproveSessionDesc") },
  { value: "ask", label: msgKey("settings.askEachWrite"), description: msgKey("settings.approvalBeforeWriteDesc") },
  { value: "readonly", label: msgKey("common.readOnlyText"), description: msgKey("settings.blockWritesAndCommands") },
];
