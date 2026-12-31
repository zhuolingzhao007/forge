import { colorScheme, Text, token, View } from "nsh";
import { titleBar } from "nsh/desktop";
import { Button, Separator } from "../ui/shadcn";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { t } from "../i18n";

/** Clean desktop titlebar shell built on nsh-shadcn buttons and semantic tokens. */
export function TopBar(props: { state: AppState }) {
  const s = props.state;
  const activeTaskCount = () => s.activeRuns().length;
  const statusTone = () => {
    if (!s.backendOk()) return { bg: token("danger-weak"), dot: token("danger"), fg: token("danger"), text: t("status.backendDisconnected") };
    if (s.anyBusy()) {
      return {
        bg: token("accent-weak"),
        dot: token("primary"),
        fg: token("accent"),
        text: activeTaskCount() > 1 ? t("mission.runningTasks", { n: activeTaskCount() }) : t("status.runningTitle"),
      };
    }
    return { bg: token("success-weak"), dot: token("success"), fg: token("success"), text: t("status.runtimeReady") };
  };

  return (
    <View
      class="flex-row items-center bg-surface"
      desktop={{ windowDrag: true }}
      style={{
        height: 48,
        flexShrink: 0,
        paddingLeft: Math.max(titleBar().left, 78) + 10,
        paddingRight: 12,
        borderBottomWidth: 1,
        borderBottomColor: token("border"),
      }}
    >
      <View class="flex-row items-center gap-2" style={{ flexShrink: 0 }}>
        <View
          class="items-center justify-center rounded-[7px]"
          style={{ width: 22, height: 22, backgroundColor: token("primary") }}
        >
          <View class="text-primary-foreground"><Icon name="sparkles" size={12} /></View>
        </View>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 650, letterSpacing: -0.15 }}>
          Forge
        </Text>
      </View>

      <Separator orientation="vertical" class="mx-2.5" style={{ height: 14 }} />
      <Text class="text-[12px] text-muted-foreground">{t("nav.workspace")}</Text>

      <View class="flex-1" />

      <View
        class="flex-row items-center gap-1.5 rounded-full px-2.5 mr-1.5"
        style={{ height: 24, backgroundColor: statusTone().bg, flexShrink: 0 }}
      >
        <View class="rounded-full" style={{ width: 6, height: 6, backgroundColor: statusTone().dot }} />
        <Text class="text-[11px] whitespace-nowrap" style={{ color: statusTone().fg, fontWeight: 550 }}>
          {statusTone().text}
        </Text>
      </View>

      <View class="flex-row items-center gap-0.5">
        <Button
          variant="ghost"
          size="icon-sm"
          accessibilityLabel={t("onboarding.title")}
          testID="onboarding-open"
          onPress={() => s.openOnboarding()}
          class="rounded-[7px] text-muted-foreground hover:text-foreground"
        >
          <Icon name="sparkles" size={15} />
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          accessibilityLabel={t("action.toggleTheme")}
          testID="theme-toggle"
          onPress={() => s.toggleTheme()}
          class="rounded-[7px] text-muted-foreground hover:text-foreground"
        >
          <Icon name={colorScheme() === "dark" ? "sun" : "moon"} size={15} />
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          accessibilityLabel={t("common.settings")}
          testID="settings-open"
          onPress={() => s.openSettings("general")}
          class="rounded-[7px] text-muted-foreground hover:text-foreground"
        >
          <Icon name="settings" size={15} />
        </Button>
      </View>
    </View>
  );
}
