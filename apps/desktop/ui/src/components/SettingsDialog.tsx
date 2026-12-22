import { colorScheme, effect, Scroll, signal, Text, View } from "nsh";
import { Dialog } from "nsh/base";
import { Icon } from "ui-native";
import { resolveProviderId } from "../lib/models";
import type { AppState } from "../store";
import { Btn, IconBtn } from "../ui/primitives";
import { DataTab } from "./settings/DataTab";
import { createSettingsDraft, type SettingsTab } from "./settings/draft";
import { GeneralTab } from "./settings/GeneralTab";
import { ModelsTab } from "./settings/ModelsTab";
import { TeamTab } from "./settings/TeamTab";

const TABS: { id: SettingsTab; label: string; icon: string }[] = [
  { id: "general", label: "通用", icon: "sliders-horizontal" },
  { id: "models", label: "模型与供应商", icon: "cpu" },
  { id: "team", label: "团队默认", icon: "git-branch" },
  { id: "data", label: "数据与关于", icon: "database" },
];

export function SettingsDialog(props: { state: AppState }) {
  const s = props.state;
  const tab = signal<SettingsTab>("general");
  const draft = createSettingsDraft();

  let wasOpen = false;
  effect(() => {
    if (!s.settingsOpen()) {
      wasOpen = false;
      return;
    }
    if (wasOpen) return;
    wasOpen = true;
    const mv = s.settings().model || s.model() || "auto";
    draft.provider.set(resolveProviderId(mv, s.providers()));
    draft.defaultModel.set(mv);
    draft.thinkingLevel.set(s.settings().thinkingLevel || "medium");
    draft.sandboxTier.set(s.settings().sandboxTier || "workspace");
    draft.contextMode.set(s.settings().contextMode);
    draft.shortcutHints.set(s.settings().showShortcutHints);
    const savedTheme = s.settings().theme;
    draft.theme.set(savedTheme === "dark" || (savedTheme !== "light" && colorScheme() === "dark") ? "dark" : "light");
    draft.teamAgents.set(s.teamMaxAgents());
    draft.teamVerify.set(s.teamVerifyLevel());
    draft.teamVerifyNodes.set(s.teamVerifyNodes());
    tab.set("general");
    draft.openErr.set("");
    draft.modelHint.set("");
    void s.loadMcpServers();
  });

  const save = () => {
    void s.saveSettings({
      model: draft.defaultModel(),
      thinkingLevel: draft.thinkingLevel(),
      sandboxTier: draft.sandboxTier(),
      contextMode: draft.contextMode(),
      showShortcutHints: draft.shortcutHints(),
      theme: draft.theme(),
      teamMaxAgents: Number(draft.teamAgents()) || 2,
      teamVerifyLevel: draft.teamVerify(),
      teamVerifyNodes: draft.teamVerifyNodes(),
    });
    s.settingsOpen.set(false);
  };

  return (
    <Dialog
      open={s.settingsOpen()}
      animation="fade"
      role="dialog"
      accessibilityLabel="设置"
      style={{ flex: 1 }}
      onOpenChange={(e) => {
        if (!e.open) s.settingsOpen.set(false);
      }}
      onCancel={() => s.settingsOpen.set(false)}
    >
      <View
        class="fixed inset-0"
        style={{ backgroundColor: "rgba(16,24,40,0.35)" }}
        onPress={() => s.settingsOpen.set(false)}
      />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View
          class="flex-col overflow-hidden rounded-[14px] border border-border bg-surface"
          style={{
            width: 760,
            maxWidth: "94%",
            height: 560,
            maxHeight: "86%",
            boxShadow: "0 8px 24px rgba(16,24,40,0.16), 0 2px 6px rgba(16,24,40,0.08)",
          }}
        >
          <View class="flex-row items-center justify-between border-b border-border px-4 py-3.5" style={{ flexShrink: 0 }}>
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>设置</Text>
            <IconBtn name="x" label="关闭" size={15} onPress={() => s.settingsOpen.set(false)} testID="settings-close" />
          </View>

          <View class="flex-1 flex-row" style={{ minHeight: 0 }}>
            <View class="flex-col gap-0.5 border-r border-border bg-surface-2 p-2" style={{ width: 172, flexShrink: 0 }}>
              <Each of={TABS} key={(t) => t.id}>
                {(t) => (
                  <Btn
                    variant="nav"
                    active={tab() === t().id}
                    onPress={() => tab.set(t().id)}
                    class="w-full justify-start"
                    testID={"settings-tab-" + t().id}
                  >
                    <Icon name={t().icon} size={15} />
                    <Text class="text-[12.5px]" style={{ fontWeight: tab() === t().id ? 550 : 400 }}>{t().label}</Text>
                  </Btn>
                )}
              </Each>
              <View class="flex-1" />
              <View class="px-2 pb-1">
                <Text class="text-[10.5px] text-faint" style={{ lineHeight: 15 }}>{"设置保存在\n"}{s.dataDir() ? s.dataDir() + "/ui-settings.json" : "~/.forge/ui-settings.json"}</Text>
              </View>
            </View>

            <Scroll class="flex-1" style={{ minHeight: 0 }}>
              <View class="flex-col px-4 py-4">
                <If when={tab() === "general"}>
                  <GeneralTab s={s} draft={draft} />
                </If>
                <If when={tab() === "models"}>
                  <ModelsTab s={s} draft={draft} />
                </If>
                <If when={tab() === "team"}>
                  <TeamTab s={s} draft={draft} />
                </If>
                <If when={tab() === "data"}>
                  <DataTab s={s} draft={draft} />
                </If>
              </View>
            </Scroll>
          </View>

          <View class="flex-row items-center justify-between gap-2 border-t border-border px-4 py-3" style={{ flexShrink: 0 }}>
            <Text class="text-[11px] text-faint">修改不会自动保存</Text>
            <View class="flex-row items-center gap-2">
              <Btn onPress={() => s.settingsOpen.set(false)} testID="settings-cancel">
                <Text class="text-[13px] text-foreground" style={{ fontWeight: 550 }}>取消</Text>
              </Btn>
              <Btn variant="primary" onPress={save} testID="settings-save">
                <Text class="text-[13px] text-primary-foreground" style={{ fontWeight: 550 }}>保存</Text>
              </Btn>
            </View>
          </View>
        </View>
      </View>
    </Dialog>
  );
}
