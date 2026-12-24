import { signal, Text, View } from "nsh";
import type { AppState } from "../../store";
import {
  DEFAULT_APPROVAL_POLICY_OPTIONS,
  SANDBOX_TIER_OPTIONS,
} from "../../lib/settings";
import { Btn, Chip, ChoiceGroup, IconBtn } from "../../ui/primitives";
import { GroupSection, InlineAlert, InlineConfirm, SettingsPage } from "./parts";

export function PermissionsTab(props: { s: AppState }) {
  const s = props.s;
  const confirmClearAll = signal(false);

  return (
    <SettingsPage
      title="权限与安全"
      description="新对话的审批策略、命令沙箱边界，以及已记住的审批规则。"
      saving={s.settingsSaving()}
      error={s.settingsSaveError()}
      onDismissError={s.clearSettingsSaveError}
    >
      <GroupSection
        title="默认审批策略"
        icon="shield-check"
        footnote="只影响新建对话；已存在的对话保留在输入框底部为其选择的审批策略。当前对话可随时在输入框底部切换。"
      >
        <ChoiceGroup
          options={DEFAULT_APPROVAL_POLICY_OPTIONS}
          value={s.settings().defaultApprovalPolicy || "allow"}
          onChange={(v) => void s.saveSettings({ defaultApprovalPolicy: v })}
          label="默认审批策略"
          testIDPrefix="settings-default-policy"
        />
      </GroupSection>

      <GroupSection
        title="命令沙箱层级"
        icon="terminal"
        footnote="沙箱层级作用于 run_command 工具，对所有对话与团队 worker 生效，独立于审批策略。"
      >
        <ChoiceGroup
          options={SANDBOX_TIER_OPTIONS}
          value={s.settings().sandboxTier || "workspace"}
          onChange={(v) => void s.saveSettings({ sandboxTier: v })}
          label="命令沙箱层级"
          testIDPrefix="settings-sandbox"
        />
      </GroupSection>

      <GroupSection
        title="已记住的审批规则"
        icon="clock"
        action={
          <If when={s.approvalOverview().totalRules > 0}>
            <If
              when={confirmClearAll()}
              else={
                <Btn variant="pill" onPress={() => confirmClearAll.set(true)} testID="approval-clear-all-open">
                  <Text class="text-[11.5px] text-danger">清空全部</Text>
                </Btn>
              }
            >
              <InlineConfirm
                prompt="清空全部对话的记住规则？"
                confirmLabel="确认清空"
                busy={s.approvalOverviewBusy()}
                onCancel={() => confirmClearAll.set(false)}
                onConfirm={() => {
                  void s.mutateApprovalOverview({ clearAll: true }).then((ok) => {
                    if (ok) confirmClearAll.set(false);
                  });
                }}
                testIDPrefix="approval-clear-all"
              />
            </If>
          </If>
        }
      >
        <If when={s.approvalOverviewError() !== ""}>
          <View class="p-3">
            <InlineAlert tone="danger" text={s.approvalOverviewError()} />
          </View>
        </If>
        <If when={s.approvalOverview().threads.length === 0 && s.approvalOverviewError() === ""}>
          <View class="px-3.5 py-4">
            <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
              还没有记住的规则。当审批策略为「每次询问」时，在审批卡片点击「总是允许」，对应规则会按对话记录在这里。
            </Text>
          </View>
        </If>
        <Each of={s.approvalOverview().threads} key={(t) => t.threadId}>
          {(t, i) => (
            <View class={"flex-col" + (i() > 0 ? " border-t border-border" : "")}>
              <View class="flex-row items-center justify-between gap-2 px-3.5 py-2 bg-surface-2 border-b border-border">
                <View class="flex-row items-center gap-2 flex-1" style={{ minWidth: 0 }}>
                  <Text class="text-[12.5px] text-foreground truncate" style={{ fontWeight: 600 }}>{t().title}</Text>
                  <Chip label={`${t().count} 条`} />
                  <If when={t().project !== ""}>
                    <Text class="text-[11px] text-faint truncate">{t().project}</Text>
                  </If>
                </View>
                <Btn
                  variant="pill"
                  disabled={s.approvalOverviewBusy()}
                  onPress={() => void s.mutateApprovalOverview({ threadId: t().threadId, clearThread: true })}
                  testID={"approval-thread-clear-" + t().threadId}
                >
                  <Text class="text-[11.5px] text-foreground">清空此对话</Text>
                </Btn>
              </View>
              <View class="flex-row flex-wrap gap-1.5 px-3.5 py-2.5">
                <Each
                  of={[
                    ...t().commandPrefixes.map((v) => ({ kind: "cmd", value: v })),
                    ...t().actions.map((v) => ({ kind: "act", value: v })),
                  ]}
                  key={(r) => r.kind + ":" + r.value}
                >
                  {(r, idx) => (
                    <View class="flex-row items-center rounded-[6px] border border-border bg-surface-2 pl-2 overflow-hidden">
                      <Text class="font-mono text-[11px] text-foreground">{r().kind === "cmd" ? "$ " + r().value : r().value}</Text>
                      <IconBtn
                        name="x"
                        label={"移除规则 " + r().value}
                        size={11}
                        variant="icon-sm"
                        onPress={() => {
                          void s.mutateApprovalOverview(
                            r().kind === "cmd"
                              ? { threadId: t().threadId, removeCommand: r().value }
                              : { threadId: t().threadId, removeAction: r().value },
                          );
                        }}
                        testID={"approval-rule-remove-" + t().threadId + "-" + idx()}
                      />
                    </View>
                  )}
                </Each>
              </View>
            </View>
          )}
        </Each>
      </GroupSection>
      <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
        「总是允许」只对对应对话的 Ask 策略生效；Deny（只读）策略下记住的规则不会绕过限制。修改对之后发起的运行立即生效，正在执行中的运行不受影响。
      </Text>
    </SettingsPage>
  );
}
