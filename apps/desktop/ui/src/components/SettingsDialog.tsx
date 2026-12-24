import { effect, keymap, Scroll, signal, Text, View } from "nsh";
import { Dialog, Input } from "nsh/base";
import { Icon } from "ui-native";
import { filterSettingsSections, groupSettingsSections } from "../lib/settings";
import type { AppState } from "../store";
import { Btn, IconBtn, inputClass } from "../ui/primitives";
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

export function SettingsDialog(props: { state: AppState }) {
  const s = props.state;
  const navQuery = signal("");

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

  // Lazy per-section data loading whenever a data-backed section becomes visible.
  effect(() => {
    if (!s.settingsOpen()) return;
    const sec = s.settingsSection();
    // Defer signal-writing async loads outside the effect graph run.
    setTimeout(() => {
      if (!s.settingsOpen() || s.settingsSection() !== sec) return;
      if (sec === "mcp") void s.loadMcpServers();
      else if (sec === "permissions") void s.loadApprovalOverview();
      else if (sec === "context") void s.loadContextIndexStats();
      else if (sec === "data") void s.loadSystemInfo();
      else if (sec === "skills") void s.loadSkills();
      else if (sec === "memory") void s.loadKnowledge();
      else if (sec === "cost") void s.refreshObservability();
      else if (sec === "evolution") void s.loadEvolution();
      else if (sec === "lab") void s.loadLab();
      else if (sec === "fabric") void s.loadFabric();
    }, 0);
  });

  return (
    <Dialog
      open={s.settingsOpen()}
      animation="fade"
      role="dialog"
      accessibilityLabel="设置"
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
          <View class="flex-row items-center justify-between border-b border-border px-4" style={{ height: 52, flexShrink: 0 }}>
            <Text class="text-[14px] text-foreground" style={{ fontWeight: 650 }}>设置</Text>
            <IconBtn name="x" label="关闭设置" size={15} onPress={closeSettings} testID="settings-close" />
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
                    placeholder="搜索设置…"
                    accessibilityLabel="搜索设置"
                    testID="settings-search"
                    class={inputClass + " pl-7 text-[12px]"}
                    style={{ height: 30 }}
                  />
                </View>
              </View>

              <Scroll class="flex-1" style={{ minHeight: 0 }}>
                <View class="flex-col gap-1">
                  <Each of={groupSettingsSections(filterSettingsSections(navQuery()))} key={(g) => g.group}>
                    {(g) => (
                      <View class="flex-col gap-[2px]">
                        <View class="px-2 pt-1.5 pb-[2px]">
                          <Text class="text-[11px] text-faint" style={{ fontWeight: 600 }}>{g().group}</Text>
                        </View>
                        <Each of={g().items} key={(item) => item.id}>
                          {(item) => (
                            <Btn
                              variant="nav"
                              active={s.settingsSection() === item().id}
                              onPress={() => s.settingsSection.set(item().id)}
                              class="w-full justify-start"
                              testID={"settings-tab-" + item().id}
                            >
                              <Icon name={item().icon} size={14} />
                              <Text class="text-[12.5px]" style={{ fontWeight: s.settingsSection() === item().id ? 550 : 400 }}>
                                {item().label}
                              </Text>
                            </Btn>
                          )}
                        </Each>
                      </View>
                    )}
                  </Each>
                  <If when={filterSettingsSections(navQuery()).length === 0}>
                    <Text class="px-2.5 py-3 text-[12px] text-faint">没有匹配「{navQuery().trim()}」的设置项。</Text>
                  </If>
                </View>
              </Scroll>

              <View class="px-2 pt-2.5 mt-1.5 border-t border-border">
                <Text class="font-mono text-[10.5px] text-faint truncate" style={{ minWidth: 0 }}>
                  {(s.dataDir() || "~/.forge") + "/ui-settings.json"}
                </Text>
              </View>
            </View>

            <View class="flex-1" style={{ minWidth: 0, minHeight: 0 }}>
              <If when={s.settingsSection() === "general"}><GeneralTab s={s} /></If>
              <If when={s.settingsSection() === "models"}><ModelsTab s={s} /></If>
              <If when={s.settingsSection() === "permissions"}><PermissionsTab s={s} /></If>
              <If when={s.settingsSection() === "context"}><ContextTab s={s} /></If>
              <If when={s.settingsSection() === "mcp"}><McpTab s={s} /></If>
              <If when={s.settingsSection() === "team"}><TeamTab s={s} /></If>
              <If when={s.settingsSection() === "data"}><DataTab s={s} /></If>
              <If when={s.settingsSection() === "skills"}><SkillsView state={s} /></If>
              <If when={s.settingsSection() === "memory"}><KnowledgeView state={s} /></If>
              <If when={s.settingsSection() === "cost"}><CostView state={s} /></If>
              <If when={s.settingsSection() === "evolution"}><EvolutionView state={s} /></If>
              <If when={s.settingsSection() === "lab"}><LabView state={s} /></If>
              <If when={s.settingsSection() === "fabric"}><FabricView state={s} /></If>
            </View>
          </View>
        </View>
      </View>
    </Dialog>
  );
}
