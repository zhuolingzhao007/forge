import { colorScheme, Text, token, View } from "nsh";
import { titleBar } from "nsh/desktop";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { IconBtn } from "../ui/primitives";

/** Custom hidden-title-bar shell: brand, global Context Mode badge, runtime status and window actions. */
export function TopBar(props: { state: AppState }) {
  const s = props.state;
  const dotClass = () => {
    if (!s.backendOk()) return "bg-danger";
    if (s.anyBusy()) return "bg-primary animate-pulse";
    return "bg-success";
  };
  return (
    <View
      class="flex-row items-center gap-2 border-b border-border bg-surface"
      desktop={{ windowDrag: true }}
      style={{
        height: 52,
        flexShrink: 0,
        paddingLeft: Math.max(titleBar().left, 78) + 12,
        paddingRight: 12,
      }}
    >
      <View class="flex-row items-center gap-2 pr-1" style={{ flexShrink: 0 }}>
        <View
          class="items-center justify-center rounded-[8px]"
          style={{
            width: 26,
            height: 26,
            backgroundImage: `linear-gradient(135deg, ${token("primary")}, ${token("brand-end")})`,
            boxShadow: `0 2px 6px ${token("accent-weak")}`,
          }}
        >
          <Text class="text-[13px] text-primary-foreground" style={{ fontWeight: 700 }}>F</Text>
        </View>
        <Text class="text-[15px] text-foreground" style={{ fontWeight: 650, letterSpacing: -0.15 }}>Forge</Text>
        <View class="bg-border" style={{ width: 1, height: 18, marginLeft: 4, marginRight: 2, flexShrink: 0 }} />
        <Text class="text-[12px] text-faint">工作台</Text>
      </View>

      <View class="flex-1" />

      <If when={s.settings().contextMode}>
        <View
          class="flex-row items-center gap-1.5 h-[26px] rounded-full border border-primary bg-accent-weak px-2.5 text-accent transition duration-150 active:scale-[0.98]"
          role="button"
          accessibilityLabel="Context Mode 已开启，打开设置"
          testID="context-mode-indicator"
          onPress={() => s.settingsOpen.set(true)}
        >
          <Icon name="database" size={12} />
          <Text class="text-[11px]" style={{ fontWeight: 550 }}>Context Mode</Text>
        </View>
      </If>

      <View class="flex-row items-center gap-[7px] h-[28px] rounded-full border border-border bg-surface-2 px-2.5">
        <View
          class={dotClass() + " rounded-full"}
          style={{ width: 7, height: 7, boxShadow: `0 0 0 3px ${token("success-weak")}` }}
        />
        <Text class="text-[11.5px] text-muted-foreground whitespace-nowrap">
          {!s.backendOk() ? "后端未连接" : s.teamRunning() ? "团队执行中" : s.busy() ? "执行中" : "Runtime 就绪"}
        </Text>
      </View>

      <IconBtn
        name={colorScheme() === "dark" ? "sun" : "moon"}
        label="切换主题"
        onPress={() => s.toggleTheme()}
        testID="theme-toggle"
      />
      <IconBtn name="settings" label="设置" onPress={() => s.settingsOpen.set(true)} testID="settings-open" />
    </View>
  );
}
