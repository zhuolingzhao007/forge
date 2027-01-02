import { Text, View } from "nsh";
import { MAX_AGENTS_OPTIONS, MISSION_CONFIRM_MODE_OPTIONS } from "../../lib/settings";
import type { AppState } from "../../store";
import { Btn, ChoiceGroup, SegmentedChoice } from "../../ui/primitives";
import { GroupSection, SettingRow, SettingsPage } from "./parts";
import { TeamConceptsPopover } from "../mission/TeamConceptsPopover";
import { t, isMessageKey } from "../../i18n";

export function TeamTab(props: { s: AppState }) {
  const s = props.s;
  return (
    <SettingsPage
      title={t("common.team")}
      description={t("settings.mission.newDefaultsDesc")}
      saving={s.settingsSaving()}
      error={s.settingsSaveError()}
      onDismissError={s.clearSettingsSaveError}
    >
      <GroupSection
        title={t("settings.mission.defaultConfirmMode")}
        icon="shield-check"
        footnote={t("settings.missionDefaultScopeNote")}
      >
        <ChoiceGroup
          options={MISSION_CONFIRM_MODE_OPTIONS.map((o) => ({ ...o, title: t(o.title), description: o.description ? t(o.description) : undefined }))}
          value={s.settings().missionConfirmMode || "key"}
          onChange={(v) => void s.saveSettings({ missionConfirmMode: v })}
          label={t("settings.mission.defaultConfirmMode")}
          testIDPrefix="settings-mission-mode"
        />
      </GroupSection>

      <GroupSection
        title={t("mission.parallelExecution")}
        icon="users"
        footnote={t("mission.writeScopeNote")}
      >
        <SettingRow label={t("settings.defaultMaxAgents")} description={t("mission.maxAgentsHint")}>
          <SegmentedChoice
            options={MAX_AGENTS_OPTIONS.map((o) => ({ ...o, label: isMessageKey(o.label) ? t(o.label) : o.label }))}
            value={String(s.settings().defaultMaxAgents || 3)}
            onChange={(v) => void s.saveSettings({ defaultMaxAgents: Number(v) })}
            label={t("settings.defaultMaxAgents")}
            testIDPrefix="settings-max-agents"
          />
        </SettingRow>
      </GroupSection>

      <GroupSection title={t("settings.models.projectConfigDesc")} icon="cpu">
        <SettingRow
          label={t("mission.teamDefaultModelLabel")}
          description={t("settings.models.followDefaultLabel", { model: s.settings().model || "auto", level: s.settings().thinkingLevel || "medium" })}
        >
          <Btn variant="pill" onPress={() => s.selectSettingsSection("models")} testID="team-goto-models">
            <Text class="text-[12px] text-foreground">{t("settings.models.goToModelSettings")}</Text>
          </Btn>
        </SettingRow>
        <SettingRow
          label={t("mission.projectTeamConfig")}
          description={t("project.agentTomlDesc")}
          divided
        >
          <Btn
            variant="pill"
            disabled={!s.project() || s.projectOverview()?.phase === "unavailable"}
            onPress={() => void s.openPath(s.project()!.root)}
            testID="team-open-project"
          >
            <Text class="text-[12px] text-foreground">{t("action.openProjectFolder")}</Text>
          </Btn>
        </SettingRow>
      </GroupSection>

      <GroupSection title={t("graph.concepts")} icon="book-open">
        <SettingRow
          label={t("settings.pipelineDesc")}
          description={t("mission.templatesExplainerDesc")}
        >
          <TeamConceptsPopover triggerTestID="settings-team-concepts-trigger" triggerLabel={t("action.learnMore")} />
        </SettingRow>
      </GroupSection>
    </SettingsPage>
  );
}
