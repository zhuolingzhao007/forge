import { effect, reduceMotion, signal, Scroll, Text, View } from "nsh";
import { Dialog } from "../ui/overlays";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { projectPathLabel } from "../ui/format";
import { Btn, Chip } from "../ui/primitives";
import { AnimatedIcon, EntryView, SwitchView } from "../ui/MotionView";
import { CARD_IN, DETAIL_IN, MOTION } from "../ui/motion";
import { t, msgKey, type MessageKey } from "../i18n";

const CAPABILITIES = [
  { icon: "message-square", title: msgKey("settings.approval.chatPlanTitle"), desc: msgKey("chat.planFirstDesc") },
  { icon: "git-branch", title: msgKey("mission.parallelQueueTitle"), desc: msgKey("chat.concurrentFollowUpHint") },
  { icon: "shield-check", title: msgKey("git.reviewAndRevert"), desc: msgKey("settings.reviewRevertDesc") },
  { icon: "sparkles", title: msgKey("nav.engineeringWorkspace"), desc: msgKey("settings.featuresOverviewDesc") },
];

const TIPS: MessageKey[] = [
  msgKey("composer.atMentionHint"),
  msgKey("chat.composerSwitchHint"),
  msgKey("onboarding.rightPanelHint"),
  msgKey("onboarding.sidebarGuide"),
];

function StepDots(props: { step: () => number }) {
  return (
    <View class="flex-row items-center gap-1.5">
      <Each of={[0, 1, 2]} key="index">
        {(i) => (
          <View
            class={i() === props.step() ? "rounded-full bg-primary" : "rounded-full bg-border"}
            style={{ width: i() === props.step() ? 18 : 6, height: 6, transitionProperty: "width, background-color", transitionDuration: reduceMotion() ? 0 : MOTION.slow }}
          />
        )}
      </Each>
    </View>
  );
}

function CheckRow(props: { ok: () => boolean; label: string; detail: () => string }) {
  return (
    <View class="flex-row items-center gap-2 rounded-[8px] border border-border bg-surface-2 px-3 py-2">
      <View class={props.ok() ? "text-success" : "text-warning"}>
        <AnimatedIcon identity={props.ok()} name={props.ok() ? "circle-check" : "circle-alert"} size={14} />
      </View>
      <View class="flex-col flex-1" style={{ minWidth: 0 }}>
        <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{props.label}</Text>
        <Text class="text-[11px] text-muted-foreground truncate">{props.detail()}</Text>
      </View>
    </View>
  );
}

/** First-run onboarding: welcome, environment checks, and first-task tips. */
export function OnboardingDialog(props: { state: AppState }) {
  const s = props.state;
  const step = signal(0);
  let autoShown = false;
  let wasOpen = false;
  effect(() => {
    if (!autoShown && s.dataDir() !== "" && s.projects().length === 0 && !s.settings().onboardingDone) {
      autoShown = true;
      s.onboardingOpen.set(true);
    }
  });
  effect(() => {
    const open = s.onboardingOpen();
    if (open && !wasOpen) step.set(0);
    wasOpen = open;
  });
  const next = () => step.set(Math.min(2, step() + 1));
  const prev = () => step.set(Math.max(0, step() - 1));
  const openSettings = () => {
    s.onboardingOpen.set(false);
    s.settingsOpen.set(true);
  };
  return (
    <Dialog
      open={s.onboardingOpen()}
      role="dialog"
      accessibilityLabel={t("onboarding.title")}
      style={{ flex: 1 }}
      onOpenChange={(e) => {
        if (!e.open) void s.completeOnboarding();
      }}
      onCancel={() => void s.completeOnboarding()}
    >
      <View
        class="fixed inset-0"
        style={{ backgroundColor: "rgba(16,24,40,0.35)" }}
        onPress={() => s.onboardingOpen.set(false)}
      />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View
          class="flex-col overflow-hidden rounded-[16px] border border-border bg-surface"
          style={{
            width: 660,
            maxWidth: "94%",
            height: 470,
            maxHeight: "88%",
            boxShadow: "0 10px 30px rgba(16,24,40,0.18), 0 2px 8px rgba(16,24,40,0.08)",
          }}
        >
          <View class="flex-row items-center gap-2 border-b border-border px-4 py-3" style={{ flexShrink: 0 }}>
            <View class="text-accent">
              <Icon name="sparkles" size={15} />
            </View>
            <Text class="text-[13.5px] text-foreground flex-1" style={{ fontWeight: 600 }}>{t("onboarding.title")}</Text>
            <StepDots step={step} />
            <Btn variant="pill" onPress={() => void s.completeOnboarding()} testID="onboarding-skip">
              <Text class="text-[11.5px] text-muted-foreground">{t("onboarding.skipTour")}</Text>
            </Btn>
          </View>

          <Scroll class="flex-1" style={{ minHeight: 0 }}>
          <SwitchView identity={step()} preset={DETAIL_IN} class="flex-col px-5 py-4" testID="onboarding-step-content">
            <If when={step() === 0}>
              <View class="flex-col gap-3">
                <Text class="text-[20px] text-foreground" style={{ fontWeight: 700, letterSpacing: -0.3 }}>
                  {t("onboarding.welcomeTitle")}
                </Text>
                <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 20 }}>
                  {t("onboarding.forgeIntroDesc")}
                </Text>
                <View class="grid grid-cols-2 gap-2 pt-1">
                  <Each of={CAPABILITIES} key={(c) => c.title}>
                    {(cap, index) => (
                      <EntryView preset={CARD_IN} delay={index() * 35} class="flex-row items-start gap-2 rounded-[10px] border border-border bg-surface-2 px-3 py-2.5">
                        <View class="text-accent" style={{ marginTop: 1 }}>
                          <Icon name={cap().icon} size={14} />
                        </View>
                        <View class="flex-col gap-0.5 flex-1" style={{ minWidth: 0 }}>
                          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t(cap().title)}</Text>
                          <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t(cap().desc)}</Text>
                        </View>
                      </EntryView>
                    )}
                  </Each>
                </View>
              </View>
            </If>

            <If when={step() === 1}>
              <View class="flex-col gap-2.5">
                <Text class="text-[16px] text-foreground" style={{ fontWeight: 650 }}>{t("onboarding.connectTitle")}</Text>
                <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                  {t("onboarding.readyChecklistHint")}
                </Text>
                <View class="flex-row gap-2 pt-1">
                  <View class="flex-1">
                    <CheckRow
                      ok={() => s.project() !== null}
                      label={t("common.workspace")}
                      detail={() => (s.project() ? s.project()!.name + " · " + projectPathLabel(s.project()!.root) : t("project.noProjectOpenHintYet"))}
                    />
                  </View>
                  <Btn variant="pill" onPress={() => void s.openProject()} testID="onboarding-open-project">
                    <Icon name="folder-open" size={12} />
                    <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>{t("action.openProject")}</Text>
                  </Btn>
                </View>
                <CheckRow
                  ok={() => s.backendOk()}
                  label={t("settings.rustRuntimeDirLabel")}
                  detail={() => `${s.backendOk() ? t("status.connected") : t("status.offline")} · ${s.dataDir() || "~/.forge"}`}
                />
                <View class="flex-row gap-2">
                  <View class="flex-1">
                    <CheckRow
                      ok={() => s.models().length > 0 && !s.modelConfigError()}
                      label={t("settings.modelsProviders")}
                      detail={() =>
                        s.modelConfigError()
                          ? s.modelConfigError() || t("error.modelConfigError")
                          : t("settings.modelsProvidersCount", { models: s.models().length, providers: s.providers().length })
                      }
                    />
                  </View>
                  <Btn variant="pill" onPress={openSettings} testID="onboarding-open-settings">
                    <Icon name="settings" size={12} />
                    <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>{t("action.configureModels")}</Text>
                  </Btn>
                </View>
                <View class="flex-row items-center gap-1.5 rounded-[8px] border border-border bg-surface px-3 py-2">
                  <Chip label={t("settings.agentPresets")} tone="accent" />
                  <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                    {s.agents().length > 0 ? t("settings.presetsAvailable", { n: s.agents().length }) : t("settings.agents.autoLoadBuiltinDesc")}
                  </Text>
                  <Chip label="MCP" />
                  <Text class="text-[11.5px] text-muted-foreground">
                    {s.mcpServers().length > 0 ? t("common.serversCount", { n: s.mcpServers().length }) : t("common.optional")}
                  </Text>
                </View>
              </View>
            </If>

            <If when={step() === 2}>
              <View class="flex-col gap-2.5">
                <Text class="text-[16px] text-foreground" style={{ fontWeight: 650 }}>{t("action.startFirstTask")}</Text>
                <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                  {t("onboarding.tipsTitle")}
                </Text>
                <View class="flex-col gap-2">
                  <Each of={TIPS} key="index">
                    {(tip, i) => (
                      <View class="flex-row items-start gap-2 rounded-[8px] border border-border bg-surface-2 px-3 py-2">
                        <View class="items-center justify-center rounded-full bg-accent-weak" style={{ width: 18, height: 18, flexShrink: 0, marginTop: 1 }}>
                          <Text class="text-[10px] text-accent" style={{ fontWeight: 650 }}>{i() + 1}</Text>
                        </View>
                        <Text class="text-[12px] text-foreground flex-1" style={{ lineHeight: 18 }}>{t(tip())}</Text>
                      </View>
                    )}
                  </Each>
                </View>
                <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 18 }}>
                  {s.project()
                    ? t("onboarding.workspaceReady", { name: s.project()!.name })
                    : t("project.noProjectOpenHintChoose")}
                </Text>
              </View>
            </If>
          </SwitchView>
          </Scroll>

          <View class="flex-row items-center gap-2 border-t border-border px-4 py-3" style={{ flexShrink: 0 }}>
            <Text class="text-[11px] text-faint">{t("common.stepOfTotal", { n: step() + 1 })}</Text>
            <View class="flex-1" />
            <If when={step() > 0}>
              <Btn variant="pill" onPress={prev} testID="onboarding-prev">
                <Text class="text-[12px] text-foreground">{t("action.previous")}</Text>
              </Btn>
            </If>
            <If when={step() < 2}>
              <Btn variant="primary" onPress={next} testID="onboarding-next">
                <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("action.next")}</Text>
              </Btn>
            </If>
            <If when={step() === 2}>
              <Btn variant="primary" onPress={() => void s.completeOnboarding()} testID="onboarding-done">
                <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("onboarding.getStarted")}</Text>
              </Btn>
            </If>
          </View>
        </View>
      </View>
    </Dialog>
  );
}
