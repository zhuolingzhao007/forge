import { colorScheme, Text, View } from "nsh";
import { Icon } from "ui-native";
import { Button } from "../../ui/shadcn";
import { COLOR_MOTION_CLASS } from "../../ui/motion";
import { CODE_PREVIEW_MARKDOWN, CODE_THEME_ROWS, codeThemeById, paletteSwatches, type CodeTheme } from "../../lib/codeThemes";
import { THEME_OPTIONS } from "../../lib/settings";
import type { AppState } from "../../store";
import { projectPathLabel } from "../../ui/format";
import { MarkdownText } from "../../ui/markdown";
import { Btn, SegmentedChoice, Switch } from "../../ui/primitives";
import { GroupSection, SettingRow, SettingsPage } from "./parts";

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
      accessibilityLabel={"代码主题 " + props.theme.label}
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
          {props.theme.label}
        </Text>
        <Text class="text-[11px] text-muted-foreground truncate">{props.theme.description}</Text>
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
      title="通用"
      description="外观主题、代码语法配色、输入体验、新手引导与工作区位置。"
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

      <GroupSection
        title="代码主题"
        icon="file-code"
        footnote="应用于对话代码块、文件审查与差异视图；每个主题包含浅色/深色两套语法配色，随「主题」自动切换。"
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
          <Text class="text-[11px] text-muted-foreground pb-2">实时预览</Text>
          <MarkdownText text={() => CODE_PREVIEW_MARKDOWN} />
        </View>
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
          description={s.project() ? projectPathLabel(s.project()!.root) : "尚未打开项目"}
        >
          <Btn
            variant="pill"
            disabled={!s.project() || s.projectOverview()?.phase === "unavailable"}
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
