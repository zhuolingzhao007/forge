import { Text, View } from "nsh";
import { t } from "../../i18n";
import { normalizeLanding } from "../../lib/orgLanding";
import type { AppState } from "../../store";
import type { OrgLandingInfo } from "../../types/orgTeam";
import { Input } from "../../ui/input";
import { SegmentedChoice, Switch } from "../../ui/primitives";

/** Landing and claim-gate policy controls bound to the current org team draft. */
export function OrgPoliciesPanel(props: { state: AppState }) {
  const s = props.state;
  const land = (): OrgLandingInfo => normalizeLanding(s.orgDraft()?.landing);
  const claimGateValue = () => s.orgDraft()?.claimGate ?? false;

  return (
    <View
      testID="org-policies-panel"
      class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3 py-2.5 mx-3 mt-2"
    >
      <Text class="text-xs font-semibold text-foreground">{t("orgTeam.policiesTitle")}</Text>
      <If when={s.orgDraft() !== null}>
        <View class="flex-row flex-wrap items-center gap-x-4 gap-y-2">
          <View class="flex-row items-center gap-2">
            <Text class="text-xs text-muted-foreground">{t("orgTeam.landingModeLabel")}</Text>
            <SegmentedChoice
              options={[
                { value: "workspaceFiles", label: t("orgTeam.landingWorkspaceFiles") },
                { value: "commitBranch", label: t("orgTeam.landingCommitBranch") },
              ]}
              value={land().mode}
              onChange={(v) => s.setOrgLandingPatch({ mode: v as OrgLandingInfo["mode"] })}
              label={t("orgTeam.landingModeLabel")}
              testIDPrefix="team-landing-mode"
            />
          </View>

          <View class="flex-row items-center gap-2">
            <Text class="text-xs text-muted-foreground">{t("orgTeam.landingApprovalLabel")}</Text>
            <SegmentedChoice
              options={[
                { value: "auto", label: t("orgTeam.landingApprovalAuto") },
                { value: "human", label: t("orgTeam.landingApprovalHuman") },
              ]}
              value={land().approval}
              onChange={(v) => s.setOrgLandingPatch({ approval: v as OrgLandingInfo["approval"] })}
              label={t("orgTeam.landingApprovalLabel")}
              testIDPrefix="team-landing-approval"
            />
          </View>

          <View class="flex-row items-center gap-2">
            <Text class="text-xs text-muted-foreground">{t("orgTeam.targetBranchLabel")}</Text>
            <View style={{ width: 150 }}>
              <Input
                testID="team-landing-target-branch-input"
                value={land().targetBranch ?? ""}
                onChange={(e) => s.setOrgLandingPatch({ targetBranch: e.value })}
                placeholder={t("orgTeam.targetBranchLabel")}
                accessibilityLabel={t("orgTeam.targetBranchLabel")}
                style={{ height: 28 }}
              />
            </View>
          </View>

          <View class="flex-row items-center gap-2">
            <Text class="text-xs text-muted-foreground">{t("orgTeam.allowPushLabel")}</Text>
            <Switch
              testID="team-landing-allow-push"
              checked={land().allowPush}
              onChange={(v) => s.setOrgLandingPatch({ allowPush: v })}
              label={t("orgTeam.allowPushLabel")}
            />
          </View>

          <View class="flex-row items-center gap-2">
            <Text class="text-xs text-muted-foreground">{t("orgTeam.claimGateLabel")}</Text>
            <Switch
              testID="team-claim-gate"
              checked={claimGateValue()}
              onChange={(v) => s.setOrgClaimGate(v)}
              label={t("orgTeam.claimGateLabel")}
            />
          </View>
        </View>
      </If>
    </View>
  );
}
