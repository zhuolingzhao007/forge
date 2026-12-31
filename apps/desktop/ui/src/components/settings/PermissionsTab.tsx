import { signal, Text, View } from "nsh";
import type { AppState } from "../../store";
import {
  DEFAULT_APPROVAL_POLICY_OPTIONS,
  SANDBOX_TIER_OPTIONS,
} from "../../lib/settings";
import { Btn, Chip, ChoiceGroup, IconBtn } from "../../ui/primitives";
import { GroupSection, InlineAlert, InlineConfirm, SettingsPage } from "./parts";
import { t } from "../../i18n";

export function PermissionsTab(props: { s: AppState }) {
  const s = props.s;
  const confirmClearAll = signal(false);

  return (
    <SettingsPage
      title={t("settings.permissionsSecurity")}
      description={t("settings.approvalSandboxDesc")}
      saving={s.settingsSaving()}
      error={s.settingsSaveError()}
      onDismissError={s.clearSettingsSaveError}
    >
      <GroupSection
        title={t("settings.defaultApprovalPolicy")}
        icon="shield-check"
        footnote={t("settings.approvalPolicyScopeDesc")}
      >
        <ChoiceGroup
          options={DEFAULT_APPROVAL_POLICY_OPTIONS.map((o) => ({ ...o, title: t(o.title), description: t(o.description) }))}
          value={s.settings().defaultApprovalPolicy || "allow"}
          onChange={(v) => void s.saveSettings({ defaultApprovalPolicy: v })}
          label={t("settings.defaultApprovalPolicy")}
          testIDPrefix="settings-default-policy"
        />
      </GroupSection>

      <GroupSection
        title={t("settings.sandboxTierLabel")}
        icon="terminal"
        footnote={t("settings.sandboxTierDesc")}
      >
        <ChoiceGroup
          options={SANDBOX_TIER_OPTIONS.map((o) => ({ ...o, title: t(o.title), description: t(o.description) }))}
          value={s.settings().sandboxTier || "workspace"}
          onChange={(v) => void s.saveSettings({ sandboxTier: v })}
          label={t("settings.sandboxTierLabel")}
          testIDPrefix="settings-sandbox"
        />
      </GroupSection>

      <GroupSection
        title={t("settings.rememberedRules")}
        icon="clock"
        action={
          <If when={s.approvalOverview().totalRules > 0}>
            <If
              when={confirmClearAll()}
              else={
                <Btn variant="pill" onPress={() => confirmClearAll.set(true)} testID="approval-clear-all-open">
                  <Text class="text-[11.5px] text-danger">{t("action.clearAll")}</Text>
                </Btn>
              }
            >
              <InlineConfirm
                prompt={t("settings.clearRememberedRules")}
                confirmLabel={t("action.confirmClear")}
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
              {t("settings.approval.noRulesHint")}
            </Text>
          </View>
        </If>
        <Each of={s.approvalOverview().threads} key={(th) => th.threadId}>
          {(th, i) => (
            <View class={"flex-col" + (i() > 0 ? " border-t border-border" : "")}>
              <View class="flex-row items-center justify-between gap-2 px-3.5 py-2 bg-surface-2 border-b border-border">
                <View class="flex-row items-center gap-2 flex-1" style={{ minWidth: 0 }}>
                  <Text class="text-[12.5px] text-foreground truncate" style={{ fontWeight: 600 }}>{th().title}</Text>
                  <Chip label={t("common.rulesCount", { count: th().count })} />
                  <If when={th().project !== ""}>
                    <Text class="text-[11px] text-faint truncate">{th().project}</Text>
                  </If>
                </View>
                <Btn
                  variant="pill"
                  disabled={s.approvalOverviewBusy()}
                  onPress={() => void s.mutateApprovalOverview({ threadId: th().threadId, clearThread: true })}
                  testID={"approval-thread-clear-" + th().threadId}
                >
                  <Text class="text-[11.5px] text-foreground">{t("action.clearChat")}</Text>
                </Btn>
              </View>
              <View class="flex-row flex-wrap gap-1.5 px-3.5 py-2.5">
                <Each
                  of={[
                    ...th().commandPrefixes.map((v) => ({ kind: "cmd", value: v })),
                    ...th().actions.map((v) => ({ kind: "act", value: v })),
                  ]}
                  key={(r) => r.kind + ":" + r.value}
                >
                  {(r, idx) => (
                    <View class="flex-row items-center rounded-[6px] border border-border bg-surface-2 pl-2 overflow-hidden">
                      <Text class="font-mono text-[11px] text-foreground">{r().kind === "cmd" ? "$ " + r().value : r().value}</Text>
                      <IconBtn
                        name="x"
                        label={t("action.removeRule", { name: r().value })}
                        size={11}
                        variant="icon-sm"
                        onPress={() => {
                          void s.mutateApprovalOverview(
                            r().kind === "cmd"
                              ? { threadId: th().threadId, removeCommand: r().value }
                              : { threadId: th().threadId, removeAction: r().value },
                          );
                        }}
                        testID={"approval-rule-remove-" + th().threadId + "-" + idx()}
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
        {t("settings.alwaysAllowNote")}
      </Text>
    </SettingsPage>
  );
}
