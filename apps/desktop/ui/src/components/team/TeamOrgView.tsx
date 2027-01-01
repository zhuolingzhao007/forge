import { signal, Text, View } from "nsh";
import { t } from "../../i18n";
import { agentDomId } from "../../lib/agentLanes";
import type { AppState } from "../../store";
import { Input } from "../../ui/input";
import { COLOR_MOTION_CLASS } from "../../ui/motion";
import { PageHeader, PageView } from "../../ui/page";
import { Btn } from "../../ui/primitives";
import { OrgChartCanvas } from "./OrgChartCanvas";
import { OrgCollabPanel } from "./OrgCollabPanel";
import { OrgPoliciesPanel } from "./OrgPoliciesPanel";
import { OrgSlotInspector } from "./OrgSlotInspector";

/** Team organization chart page: template switcher, draft editor and mission runner. */
export function TeamOrgView(props: { state: AppState }) {
  const s = props.state;
  const runObjective = signal("");

  const canArchive = () => {
    const id = s.orgDraft()?.id;
    return !!id && !id.startsWith("builtin:");
  };

  return (
    <View testID="team-org-page" class="flex-1 bg-background" style={{ flexDirection: "column", minWidth: 0, minHeight: 0 }}>
      <PageHeader title={t("orgTeam.pageTitle")} sub={s.orgDraft()?.name ?? ""} />

      <View class="flex-row flex-wrap items-center gap-1.5 border-b border-border bg-surface px-3 py-2">
        <Each of={s.orgTeams()} key={(team) => team.id}>
          {(team) => (
            <Btn
              variant="pill"
              size="xs"
              active={s.selectedOrgTeamId() === team().id}
              testID={"team-template-item-" + agentDomId(team().id)}
              onPress={() => void s.selectOrgTeam(team().id)}
            >
              <Text class={"text-[11.5px] " + (s.selectedOrgTeamId() === team().id ? "text-accent" : "text-foreground")}>
                {team().name}
              </Text>
            </Btn>
          )}
        </Each>
        <Btn size="xs" testID="team-org-new" onPress={() => s.newOrgTeamDraft()}>
          <Text class="text-[11px]">{t("orgTeam.newTeam")}</Text>
        </Btn>
      </View>

      <If when={s.orgDraft() !== null}>
        <View class="flex-row items-center flex-wrap gap-2 border-b border-border bg-surface px-3 py-2">
          <View style={{ flex: 1, minWidth: 180 }}>
            <Input
              testID="team-org-name-input"
              value={s.orgDraft()?.name ?? ""}
              onChange={(e) => s.setOrgDraftName(e.value)}
              placeholder={t("orgTeam.namePlaceholder")}
              accessibilityLabel={t("orgTeam.nameLabel")}
              style={{ height: 30 }}
            />
          </View>
          <View style={{ width: 168 }}>
            <Input
              testID="team-org-approver-input"
              value={s.orgDraft()?.approverTitle ?? ""}
              onChange={(e) => s.setOrgDraftApprover(e.value)}
              placeholder={t("orgTeam.approverLabel")}
              accessibilityLabel={t("orgTeam.approverLabel")}
              style={{ height: 30 }}
            />
          </View>
          <View style={{ width: 96 }}>
            <Input
              testID="team-org-max-agents-input"
              value={s.orgMaxAgentsText()}
              onChange={(e) => s.onOrgMaxAgentsInput(e.value)}
              placeholder={t("orgTeam.maxAgentsLabel")}
              accessibilityLabel={t("orgTeam.maxAgentsLabel")}
              style={{ height: 30 }}
            />
          </View>
          <Btn
            variant="primary"
            size="sm"
            testID="team-org-save"
            disabled={s.orgTeamSaving()}
            onPress={() => void s.saveOrgTeamDraft()}
          >
            <Text class="text-[12px] text-primary-foreground">{s.orgTeamSaving() ? t("orgTeam.saving") : t("orgTeam.save")}</Text>
          </Btn>
          <Btn size="sm" testID="team-org-duplicate" onPress={() => void s.duplicateSelectedOrgTeam()}>
            <Text class="text-[12px]">{t("orgTeam.duplicate")}</Text>
          </Btn>
          <If when={canArchive()}>
            <Btn size="sm" variant="danger" testID="team-org-archive" onPress={() => void s.archiveSelectedOrgTeam()}>
              <Text class="text-[12px]">{t("orgTeam.archive")}</Text>
            </Btn>
          </If>
        </View>
      </If>

      <If when={s.orgTeamError() !== ""}>
        <Text testID="team-org-error" class={"border-b border-border bg-surface-2 px-3 py-1.5 text-xs text-danger " + COLOR_MOTION_CLASS}>
          {s.orgTeamError()}
        </Text>
      </If>

      <View class="flex-row items-center flex-wrap gap-2 border-b border-border bg-background px-3 py-2">
        <View style={{ flex: 1, minWidth: 200 }}>
          <Input
            testID="team-org-run-objective"
            value={runObjective()}
            onChange={(e) => runObjective.set(e.value)}
            placeholder={t("orgTeam.runObjectivePlaceholder")}
            accessibilityLabel={t("orgTeam.runObjectiveLabel")}
            style={{ height: 30 }}
          />
        </View>
        <Btn variant="primary" size="sm" testID="team-org-run" onPress={() => void s.runSelectedOrgTeam(runObjective())}>
          <Text class="text-[12px] text-primary-foreground">{t("orgTeam.runButton")}</Text>
        </Btn>
        <If when={s.activeOrgMissionId() !== null}>
          <View class="flex-row items-center gap-2">
            <View testID="team-org-active-run" class="rounded-md bg-accent-weak px-2 py-1">
              <Text class="text-[11px] text-accent">{t("orgTeam.runStarted")}</Text>
            </View>
            <Btn
              size="sm"
              testID="team-org-open-mission"
              onPress={() => {
                const id = s.activeOrgMissionId();
                if (id) void s.openMission(id);
              }}
            >
              <Text class="text-[11.5px]">{t("orgTeam.openMission")}</Text>
            </Btn>
          </View>
        </If>
      </View>

      <OrgPoliciesPanel state={s} />
      <If when={s.activeOrgMissionId() !== null}>
        <OrgCollabPanel state={s} />
      </If>

      <View class="flex-1 flex-row" style={{ minHeight: 0, minWidth: 0 }}>
        <OrgChartCanvas state={s} />
        <OrgSlotInspector state={s} />
      </View>
    </View>
  );
}
