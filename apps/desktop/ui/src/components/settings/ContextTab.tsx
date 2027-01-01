import { signal, Text, View } from "nsh";
import { contextSavedRatio, formatBytes } from "../../lib/settings";
import type { AppState } from "../../store";
import { Btn, Chip, Switch } from "../../ui/primitives";
import { GroupSection, InlineAlert, InlineConfirm, SettingRow, SettingsPage } from "./parts";
import { t } from "../../i18n";

export function ContextTab(props: { s: AppState }) {
  const s = props.s;
  const confirmPurge = signal(false);
  const contextPluginEnabled = () =>
    s.plugins().find((plugin) => plugin.id === "context-mode")?.enabled ?? s.settings().contextMode;

  const statCells = () => {
    const st = s.contextIndexStats();
    return [
      { label: t("knowledge.indexedSources"), value: String(st?.sourceCount || 0) },
      { label: t("common.chunkCount"), value: String(st?.chunkCount || 0) },
      { label: t("graph.indexedSize"), value: formatBytes(st?.indexedBytes || 0) },
      { label: t("cost.previewSavingsLabel"), value: contextSavedRatio(st?.indexedBytes || 0, st?.returnedBytes || 0) },
    ];
  };

  return (
    <SettingsPage
      title={t("settings.contextAndIndexing")}
      description={t("settings.contextModeIndexDesc")}
      saving={s.settingsSaving()}
      error={s.settingsSaveError()}
      onDismissError={s.clearSettingsSaveError}
    >
      <GroupSection title={t("settings.pluginsTitle")} icon="layers" footnote={t("settings.pluginsDesc")}>
        <Each of={s.plugins()} key={(plugin) => plugin.id}>
          {(plugin, i) => (
            <SettingRow
              label={plugin().name}
              description={plugin().description}
              divided={i() > 0}
            >
              <Switch
                checked={plugin().enabled}
                onChange={(v) => void s.setPluginEnabled(plugin().id, v)}
                label={plugin().name}
                testID={"plugin-toggle-" + plugin().id}
              />
            </SettingRow>
          )}
        </Each>
        <SettingRow
          label={t("mission.statusScope")}
          description={t("common.appliesToChatsMissions")}
          divided
        >
          <Chip
            label={contextPluginEnabled() ? t("status.enabledLabel") : t("status.disabledLabel")}
            tone={contextPluginEnabled() ? "accent" : "default"}
          />
        </SettingRow>
      </GroupSection>
      <If when={s.pluginsError() !== ""}>
        <InlineAlert tone="danger" text={s.pluginsError()} />
      </If>

      <GroupSection
        title={t("knowledge.contextIndexLabel")}
        icon="database"
        action={
          <If when={!!s.contextIndexStats()?.projectName}>
            <Chip label={s.contextIndexStats()!.projectName!} />
          </If>
        }
        footnote={t("knowledge.chunkStatsNote")}
      >
        <View class="flex-row border-b border-border">
          <Each of={statCells()} key={(c) => c.label}>
            {(c, i) => (
              <View
                class={"flex-1 flex-col gap-[2px] px-3 py-3" + (i() > 0 ? " border-l border-border" : "")}
                style={{ minWidth: 0 }}
              >
                <Text class="text-[11px] text-muted-foreground">{c().label}</Text>
                <Text class="text-[16px] text-foreground tabular-nums" style={{ fontWeight: 650 }}>{c().value}</Text>
              </View>
            )}
          </Each>
        </View>
        <SettingRow
          label={s.contextIndexStats()?.hasProject === false ? t("project.noProjectOpenLabel") : t("settings.localSearchIndex")}
          description={s.contextIndexStats()?.hasProject === false ? t("project.contextModeIndexHint") : t("settings.clearIndexScopeNote")}
        >
          <If
            when={confirmPurge()}
            else={
              <Btn
                variant="pill"
                disabled={!s.contextIndexStats()?.hasProject || (s.contextIndexStats()?.sourceCount || 0) === 0 || s.contextIndexBusy()}
                onPress={() => confirmPurge.set(true)}
                testID="context-purge-index"
              >
                <Text class="text-[12px] text-danger">{s.contextIndexBusy() ? t("status.clearing") : t("action.clearContextIndex")}</Text>
              </Btn>
            }
          >
            <InlineConfirm
              prompt={t("settings.clearContextIndexConfirm")}
              confirmLabel={t("action.confirmClear")}
              busy={s.contextIndexBusy()}
              onCancel={() => confirmPurge.set(false)}
              onConfirm={() => {
                void s.purgeContextIndex().then(() => confirmPurge.set(false));
              }}
              testIDPrefix="context-purge"
            />
          </If>
        </SettingRow>
      </GroupSection>
      <If when={s.contextIndexError() !== ""}>
        <InlineAlert tone="danger" text={s.contextIndexError()} />
      </If>

      <GroupSection title={t("settings.relatedSettings")} icon="book-open">
        <SettingRow label={t("evolution.memoryExperience")} description={t("project.memoryManagedNote")}>
          <Btn
            variant="pill"
            onPress={() => s.settingsSection.set("memory")}
            testID="context-goto-knowledge"
          >
            <Text class="text-[12px] text-foreground">{t("knowledge.projectMemory")}</Text>
          </Btn>
        </SettingRow>
        <SettingRow label={t("skills.titleFull")} description={t("skills.editInSkillsHint")} divided>
          <Btn
            variant="pill"
            onPress={() => s.settingsSection.set("skills")}
            testID="context-goto-skills"
          >
            <Text class="text-[12px] text-foreground">{t("skills.title")}</Text>
          </Btn>
        </SettingRow>
        <SettingRow label={t("settings.contextBudgetTitle")} description={t("settings.contextPolicyGovernanceNote")} divided>
          <Btn
            variant="pill"
            onPress={() => s.settingsSection.set("evolution")}
            testID="context-goto-evolution"
          >
            <Text class="text-[12px] text-foreground">{t("evolution.centerTitle")}</Text>
          </Btn>
        </SettingRow>
      </GroupSection>
    </SettingsPage>
  );
}
