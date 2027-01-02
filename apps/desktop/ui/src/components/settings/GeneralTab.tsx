import { colorScheme, Text, View } from "nsh";
import { Icon } from "ui-native";
import { Button } from "../../ui/shadcn";
import { COLOR_MOTION_CLASS } from "../../ui/motion";
import { CODE_PREVIEW_MARKDOWN, CODE_THEME_ROWS, codeThemeById, paletteSwatches, type CodeTheme } from "../../lib/codeThemes";
import { THEME_OPTIONS } from "../../lib/settings";
import { SCOPE_STAGES, normalizeScope, scopeLabelKey } from "../../lib/scope";
import type { AppState } from "../../store";
import { projectPathLabel } from "../../ui/format";
import { MarkdownText } from "../../ui/markdown";
import { Btn, SegmentedChoice, Switch } from "../../ui/primitives";
import { GroupSection, SettingRow, SettingsPage } from "./parts";
import { t, isMessageKey } from "../../i18n";

function CodeThemeCard(props: { s: AppState; theme: CodeTheme; dark: boolean; active: boolean }) {
  const swatches = () => paletteSwatches(props.theme, !!props.dark);
  const active = () => !!props.active;
  return (
    <Button variant="ghost"
      class={
        "h-auto flex-1 flex-row items-center justify-start gap-2.5 rounded-[8px] border px-2.5 py-2 text-left whitespace-normal active:scale-100 " + COLOR_MOTION_CLASS + " " +
        (active() ? "border-accent bg-accent-weak hover:bg-accent-weak" : "border-border bg-surface hover:bg-surface-2")
      }
      style={{ minWidth: 0 }}
      role="button"
      accessibilityLabel={t("settings.codeTheme") + " " + (isMessageKey(props.theme.label) ? t(props.theme.label) : props.theme.label)}
      testID={"settings-code-theme-" + props.theme.id}
      onPress={() => void props.s.saveSettings({ codeTheme: props.theme.id })}
    >
      <If
        when={swatches().length > 0}
        else={
          <View class="text-muted-foreground" style={{ flexShrink: 0 }}>
            <Icon name="file-code" size={14} />
          </View>
        }
      >
        <View class="flex-row items-center gap-[2px]" style={{ flexShrink: 0 }}>
          <Each of={swatches()} key={(c, i) => "sw" + i}>
            {(c) => <View style={{ width: 4, height: 16, borderRadius: 2, backgroundColor: c() }} />}
          </Each>
        </View>
      </If>
      <View class="flex-col flex-1" style={{ minWidth: 0 }}>
        <Text class="text-[12.5px] text-foreground truncate" style={{ fontWeight: 550 }}>
          {(isMessageKey(props.theme.label) ? t(props.theme.label) : props.theme.label)}
        </Text>
        <Text class="text-[11px] text-muted-foreground truncate">{(isMessageKey(props.theme.description) ? t(props.theme.description) : props.theme.description)}</Text>
      </View>
      <If when={active()}>
        <View class="text-accent" style={{ flexShrink: 0 }} testID={"settings-code-theme-selected-" + props.theme.id}>
          <Icon name="check" size={13} />
        </View>
      </If>
    </Button>
  );
}

export function GeneralTab(props: { s: AppState }) {
  const s = props.s;
  const selectedThemeId = () => codeThemeById(s.settings().codeTheme).id;
  return (
    <SettingsPage
      title={t("settings.general")}
      description={t("settings.appearanceSectionDesc")}
      saving={s.settingsSaving()}
      error={s.settingsSaveError()}
      onDismissError={s.clearSettingsSaveError}
    >
      <GroupSection title={t("settings.scopeTitle")} icon="layers" footnote={t("settings.scopeDesc")}>
        <SettingRow label={t("settings.scopeLabel")} description={t("settings.scopeDesc")}>
          <SegmentedChoice
            options={SCOPE_STAGES.map((stage) => ({ value: stage, label: t(scopeLabelKey(stage)) }))}
            value={normalizeScope(s.settings().scope)}
            onChange={(v) => void s.setScope(normalizeScope(v))}
            label={t("settings.scopeLabel")}
            testIDPrefix="scope"
          />
        </SettingRow>
      </GroupSection>

      <GroupSection title={t("settings.appearance")} icon="sun">
        <SettingRow label={t("settings.general.themeLabel")} description={t("settings.themeApplyNote")}>
          <SegmentedChoice
            options={THEME_OPTIONS.map((o) => ({ ...o, label: t(o.label) }))}
            value={s.settings().theme || "system"}
            onChange={(v) => void s.saveSettings({ theme: v })}
            label={t("settings.general.themeLabel")}
            testIDPrefix="settings-theme"
          />
        </SettingRow>
      </GroupSection>

      <GroupSection
        title={t("settings.codeTheme")}
        icon="file-code"
        footnote={t("settings.syntaxThemeDesc")}
      >
        <View class="flex-col gap-1.5 p-3">
          <Each of={CODE_THEME_ROWS} key={(row) => row.map((t) => t.id).join("-")}>
            {(row) => (
              <View class="flex-row gap-1.5">
                <Each of={row()} key={(t) => t.id}>
                  {(t) => (
                    <CodeThemeCard
                      s={s}
                      theme={t()}
                      dark={colorScheme() === "dark"}
                      active={selectedThemeId() === t().id}
                    />
                  )}
                </Each>
              </View>
            )}
          </Each>
        </View>
        <View class="border-t border-border px-3.5 pt-3 pb-5">
          <Text class="text-[11px] text-muted-foreground pb-2">{t("common.livePreview")}</Text>
          <MarkdownText text={() => CODE_PREVIEW_MARKDOWN} />
        </View>
      </GroupSection>

      <GroupSection title={t("settings.inputInterface")} icon="message-square">
        <SettingRow label={t("settings.general.languageLabel")} description={t("settings.languageDesc")}>
          <SegmentedChoice
            options={[{ value: "zh", label: "简体中文" }, { value: "en", label: "English" }]}
            value={s.settings().language || "zh"}
            onChange={(v) => void s.saveSettings({ language: v })}
            label={t("settings.general.languageLabel")}
            testIDPrefix="settings-language"
          />
        </SettingRow>
        <SettingRow label={t("composer.shortcutHints")} description={t("settings.composerShortcutHintDesc")}>
          <Switch
            checked={s.settings().showShortcutHints}
            onChange={(v) => void s.saveSettings({ showShortcutHints: v })}
            label={t("composer.shortcutHints")}
            testID="settings-shortcut-hints"
          />
        </SettingRow>
        <SettingRow label={t("onboarding.title")} description={t("onboarding.reviewIntroDesc")} divided>
          <Btn variant="pill" onPress={() => { s.settingsOpen.set(false); s.openOnboarding(); }} testID="settings-open-onboarding">
            <Text class="text-[12px] text-foreground">{t("action.openOnboarding")}</Text>
          </Btn>
        </SettingRow>
      </GroupSection>

      <GroupSection title={t("common.workspace")} icon="folder-open">
        <SettingRow
          label={t("project.currentProject")}
          description={s.project() ? projectPathLabel(s.project()!.root) : t("project.noProjectOpenLabel")}
        >
          <Btn
            variant="pill"
            disabled={!s.project() || s.projectOverview()?.phase === "unavailable"}
            onPress={() => void s.openPath(s.project()!.root)}
            testID="settings-general-open-project"
          >
            <Text class="text-[12px] text-foreground">{t("action.revealInFinder")}</Text>
          </Btn>
          <Btn variant="pill" onPress={() => void s.openProject()} testID="settings-switch-project">
            <Text class="text-[12px] text-foreground">{t("action.switchProjectTitle")}</Text>
          </Btn>
        </SettingRow>
        <SettingRow label={t("settings.newChatDefaultModel")} description={t("settings.models.manageInModelsHint")} divided>
          <View class="flex-row items-center gap-2" style={{ maxWidth: 280 }}>
            <Text class="font-mono text-[11.5px] text-muted-foreground truncate">{s.settings().model || "auto"}</Text>
            <Btn variant="pill" onPress={() => s.settingsSection.set("models")} testID="settings-goto-models">
              <Text class="text-[12px] text-foreground">{t("action.goToModels")}</Text>
            </Btn>
          </View>
        </SettingRow>
      </GroupSection>
    </SettingsPage>
  );
}
