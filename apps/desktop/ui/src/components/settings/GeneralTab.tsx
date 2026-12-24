import { Text, View } from "nsh";
import { THEME_OPTIONS } from "../../lib/settings";
import type { AppState } from "../../store";
import { Btn, SegmentedChoice, Switch } from "../../ui/primitives";
import { GroupSection, SettingRow, SettingsPage } from "./parts";

export function GeneralTab(props: { s: AppState }) {
  const s = props.s;
  return (
    <SettingsPage
      title="通用"
      description="外观主题、输入体验、新手引导与工作区位置。"
      saving={s.settingsSaving()}
      error={s.settingsSaveError()}
      onDismissError={s.clearSettingsSaveError}
    >
      <GroupSection title="外观" icon="sun">
        <SettingRow label="主题" description="立即生效并保存；「跟随系统」随系统外观自动切换。">
          <SegmentedChoice
            options={THEME_OPTIONS}
            value={s.settings().theme || "system"}
            onChange={(v) => void s.saveSettings({ theme: v })}
            label="主题"
            testIDPrefix="settings-theme"
          />
        </SettingRow>
      </GroupSection>

      <GroupSection title="输入与界面" icon="message-square">
        <SettingRow label="输入框快捷键提示" description="在输入框底部显示「Enter 发送 · Shift+Enter 换行」。">
          <Switch
            checked={s.settings().showShortcutHints}
            onChange={(v) => void s.saveSettings({ showShortcutHints: v })}
            label="输入框快捷键提示"
            testID="settings-shortcut-hints"
          />
        </SettingRow>
        <SettingRow label="新手引导" description="重新查看核心能力介绍、工作区检查与第一个任务建议。" divided>
          <Btn variant="pill" onPress={() => { s.settingsOpen.set(false); s.openOnboarding(); }} testID="settings-open-onboarding">
            <Text class="text-[12px] text-foreground">打开新手引导</Text>
          </Btn>
        </SettingRow>
      </GroupSection>

      <GroupSection title="工作区" icon="folder-open">
        <SettingRow
          label="当前项目"
          description={s.project() ? s.project()!.root : "尚未打开项目"}
        >
          <Btn
            variant="pill"
            disabled={!s.project()}
            onPress={() => void s.openPath(s.project()!.root)}
            testID="settings-general-open-project"
          >
            <Text class="text-[12px] text-foreground">在访达中打开</Text>
          </Btn>
          <Btn variant="pill" onPress={() => void s.openProject()} testID="settings-switch-project">
            <Text class="text-[12px] text-foreground">切换项目…</Text>
          </Btn>
        </SettingRow>
        <SettingRow label="新对话默认模型" description="在「模型」分区管理默认模型、思考程度与供应商。" divided>
          <View class="flex-row items-center gap-2" style={{ maxWidth: 280 }}>
            <Text class="font-mono text-[11.5px] text-muted-foreground truncate">{s.settings().model || "auto"}</Text>
            <Btn variant="pill" onPress={() => s.settingsSection.set("models")} testID="settings-goto-models">
              <Text class="text-[12px] text-foreground">前往模型</Text>
            </Btn>
          </View>
        </SettingRow>
      </GroupSection>
    </SettingsPage>
  );
}
