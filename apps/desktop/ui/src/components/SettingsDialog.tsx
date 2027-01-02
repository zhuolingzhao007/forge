import { keymap, Scroll, signal, Text, View } from "nsh";
import { Input } from "../ui/input";
import { Dialog } from "../ui/overlays";
import { Icon } from "ui-native";
import { filterSettingsSections, groupSettingsSections, type SettingsSectionId } from "../lib/settings";
import type { AppState } from "../store";
import { PageOutlet, type Page } from "../ui/PageOutlet";
import { IconBtn } from "../ui/primitives";
import { SelectionTab, SelectionTabs } from "../ui/SelectionTabs";
import { SwitchView } from "../ui/MotionView";
import { DETAIL_IN } from "../ui/motion";
import { CostView } from "./CostView";
import { EvolutionView } from "./EvolutionView";
import { FabricView } from "./FabricView";
import { KnowledgeView } from "./KnowledgeView";
import { LabView } from "./LabView";
import { ContextTab } from "./settings/ContextTab";
import { DataTab } from "./settings/DataTab";
import { GeneralTab } from "./settings/GeneralTab";
import { McpTab } from "./settings/McpTab";
import { ModelsTab } from "./settings/ModelsTab";
import { PermissionsTab } from "./settings/PermissionsTab";
import { TeamTab } from "./settings/TeamTab";
import { SkillsView } from "./SkillsView";
import { t } from "../i18n";

export function SettingsDialog(props: { state: AppState }) {
  const s = props.state;
  const navQuery = signal("");
  const memoryScope = () => JSON.stringify([s.project()?.id, s.project()?.root]);
  const pages: Record<SettingsSectionId, Page> = {
    general: { render: () => <GeneralTab s={s} /> },
    models: { render: () => <ModelsTab s={s} /> },
    permissions: { render: () => <PermissionsTab s={s} />, load: s.loadApprovalOverview },
    team: { render: () => <TeamTab s={s} /> },
    mcp: { render: () => <McpTab s={s} />, load: s.loadMcpServers },
    skills: { render: () => <SkillsView state={s} />, load: s.loadSkills },
    memory: {
      render: () => <Each of={[memoryScope()]}>{() => <KnowledgeView state={s} />}</Each>,
      load: s.loadKnowledge,
      reloadOn: memoryScope,
    },
    context: {
      render: () => <ContextTab s={s} />,
      load: async () => { await Promise.all([s.loadPlugins(), s.loadContextIndexStats()]); },
    },
    evolution: {
      render: () => <EvolutionView state={s} />,
      load: s.loadEvolution,
      reloadOn: () => s.evolutionViewScope() === "project" ? s.project()?.id : "all",
    },
    lab: { render: () => <LabView state={s} />, load: s.loadLab },
    fabric: { render: () => <FabricView state={s} />, load: s.loadFabric, reloadOn: s.project },
    cost: { render: () => <CostView state={s} />, load: s.refreshObservability },
    data: { render: () => <DataTab s={s} />, load: s.loadSystemInfo },
  };

  // SettingsDialog stays mounted in App.tsx, so Cmd+, / Ctrl+, works even while closed.
  // Bound in component body with scope:"app" (per nsh keymap docs, window-scoped bindings need window focus).
  keymap.bind("mod+,", () => {
    s.clearSettingsSaveError();
    s.settingsOpen.set(true);
  }, { scope: "app", when: "always" });

  const closeSettings = () => {
    navQuery.set("");
    s.clearSettingsSaveError();
    s.settingsOpen.set(false);
  };

  return (
    <Dialog
      open={s.settingsOpen()}
      role="dialog"
      accessibilityLabel={t("common.settings")}
      style={{ flex: 1 }}
      onOpenChange={(e) => {
        if (!e.open) closeSettings();
      }}
      onCancel={closeSettings}
    >
      <View
        class="fixed inset-0"
        style={{ backgroundColor: "rgba(16,24,40,0.35)" }}
        onPress={closeSettings}
      />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View
          class="flex-col overflow-hidden rounded-[14px] border border-border bg-surface"
          testID="settings-modal"
          style={{
            width: 960,
            maxWidth: "95%",
            height: 680,
            maxHeight: "90%",
            boxShadow: "0 8px 24px rgba(16,24,40,0.16), 0 2px 6px rgba(16,24,40,0.08)",
          }}
        >
          <View class="flex-row items-center border-b border-border px-4 gap-2.5" style={{ height: 52, flexShrink: 0 }}>
            <Text class="text-[14px] text-foreground" style={{ fontWeight: 650 }}>{t("common.settings")}</Text>
            <SwitchView identity={s.settingsSaving() ? "saving" : s.settingsSaveError() ? "error" : "saved"} preset={DETAIL_IN} testID="settings-save-status">
              <Text class={s.settingsSaveError() ? "text-[11px] text-danger" : "text-[11px] text-faint"}>{s.settingsSaving() ? t("status.savingTitle") : s.settingsSaveError() ? t("error.saveFailed") : t("settings.autoSaveNote")}</Text>
            </SwitchView>
            <View class="flex-1" />
            <IconBtn name="x" label={t("action.closeSettings")} size={15} onPress={closeSettings} testID="settings-close" />
          </View>

          <View class="flex-1 flex-row" style={{ minHeight: 0 }}>
            <View class="flex-col border-r border-border bg-surface-2 px-2 py-2.5" style={{ width: 200, flexShrink: 0 }}>
              <View class="px-0.5 pb-2">
                <View style={{ position: "relative" }}>
                  <View class="text-faint" style={{ position: "absolute", left: 9, top: 8 }}>
                    <Icon name="search" size={13} />
                  </View>
                  <Input
                    value={navQuery()}
                    onChange={(e) => navQuery.set(e.value)}
                    placeholder={t("settings.searchPlaceholderLabel")}
                    accessibilityLabel={t("settings.searchPlaceholderSettings")}
                    testID="settings-search"
                    class="pl-7 text-[12px]"
                    style={{ height: 30 }}
                  />
                </View>
              </View>

              <Scroll class="flex-1" style={{ minHeight: 0 }}>
                <SelectionTabs orientation="vertical" accessibilityLabel={t("settings.categories")} class="gap-1">
                  <Each of={groupSettingsSections(filterSettingsSections(navQuery(), s.settings().scope))} key={(g) => g.group}>
                    {(g) => (
                      <View class="flex-col gap-[2px]">
                        <View class="px-2 pt-1.5 pb-[2px]">
                          <Text class="text-[11px] text-faint" style={{ fontWeight: 600 }}>{t(g().group)}</Text>
                        </View>
                        <Each of={g().items} key={(item) => item.id}>
                          {(item) => (
                            <SelectionTab
                              selected={s.settingsSection() === item().id}
                              onPress={() => s.settingsSection.set(item().id)}
                              class="w-full justify-start"
                              testID={"settings-tab-" + item().id}
                            >
                              <Icon name={item().icon} size={14} />
                              <Text class="text-[12.5px]" style={{ fontWeight: s.settingsSection() === item().id ? 550 : 400 }}>
                                {t(item().label)}
                              </Text>
                            </SelectionTab>
                          )}
                        </Each>
                      </View>
                    )}
                  </Each>
                  <If when={filterSettingsSections(navQuery(), s.settings().scope).length === 0}>
                    <Text class="px-2.5 py-3 text-[12px] text-faint">{t("settings.noMatchingSettings", { query: navQuery().trim() })}</Text>
                  </If>
                </SelectionTabs>
              </Scroll>

              <View class="px-2.5 pt-2 pb-2 mt-1 border-t border-border">
                <Text class="font-mono text-[10.5px] text-faint truncate" style={{ minWidth: 0, lineHeight: 16 }}>
                  {(s.dataDir() || "~/.forge") + "/ui-settings.json"}
                </Text>
              </View>
            </View>

            <View class="flex-1" style={{ minWidth: 0, minHeight: 0 }}>
              <PageOutlet active={s.settingsSection} pages={pages} visible={s.settingsOpen} />
            </View>
          </View>
        </View>
      </View>
    </Dialog>
  );
}
