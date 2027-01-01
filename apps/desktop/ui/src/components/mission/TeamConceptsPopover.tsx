import { Scroll, signal, Text, View } from "nsh";
import { Popover } from "../../ui/overlays";
import { Icon } from "ui-native";
import { VERIFY_LEVELS } from "../../lib/options";
import {
  AUTONOMY_GUIDE,
  CONFIRM_MODE_GUIDE,
  GATE_FLOW_NOTE,
  PIPELINE_GUIDE,
  REDTEAM_GATE_NOTE,
  TASK_VERIFY_NOTE_SHORT,
  VERIFY_RULES_NOTE,
} from "../../lib/teamConcepts";
import { Btn, Chip } from "../../ui/primitives";
import { SwitchView } from "../../ui/MotionView";
import { CONTROL_MOTION_CLASS } from "../../ui/motion";
import { t } from "../../i18n";

export type TeamConceptTab = "pipeline" | "confirm" | "verify";

export function TeamConceptsPopover(props: {
  triggerTestID?: string;
  triggerLabel?: string;
  initialTab?: TeamConceptTab;
  activePipeline?: () => string;
  onGoVerify?: () => void;
}) {
  const open = signal(false);
  const tab = signal<TeamConceptTab>(props.initialTab || "pipeline");
  const close = () => open.set(false);

  return (
    <Popover
      open={open()}
      onOpenChange={(e) => {
        if (e.open) tab.set(props.initialTab || tab());
        open.set(e.open);
      }}
      placement="bottom"
      align="end"
      offset={6}
      popupClass="bg-surface border border-border rounded-[12px] overflow-hidden"
      popupStyle={{ boxShadow: "0 12px 32px rgba(16,24,40,0.14)" }}
      trigger={
        <View
          class={"flex-row items-center gap-1.5 h-[28px] rounded-[8px] px-2.5 border border-border bg-surface hover:bg-surface-2 " + CONTROL_MOTION_CLASS}
          role="button"
          accessibilityLabel={t("mission.teamConceptsGuide")}
          testID={props.triggerTestID || "team-concepts-trigger"}
        >
          <View class="text-muted-foreground">
            <Icon name="book-open" size={12} />
          </View>
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
            {props.triggerLabel || t("graph.concepts")}
          </Text>
        </View>
      }
    >
      <View class="flex-col" style={{ width: 520, maxWidth: 520 }} testID="team-concepts-panel">
        <View class="flex-row items-center justify-between px-4 pt-3 pb-2.5 border-b border-border">
          <View class="flex-col gap-[1px]">
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 650 }}>{t("mission.teamModeTitle")}</Text>
            <Text class="text-[11px] text-muted-foreground">{t("mission.conceptsIndependentNote")}</Text>
          </View>
          <Btn variant="icon-sm" onPress={close} accessibilityLabel={t("action.closeConceptsGuide")} testID="team-concepts-close">
            <Icon name="x" size={13} />
          </Btn>
        </View>

        <View class="flex-col px-4 py-3 gap-3">
          <View class="flex-row flex-wrap gap-2">
            <View class="flex-1 rounded-[8px] bg-surface-2 px-2.5 py-2" style={{ minWidth: 0 }}>
              <Text class="text-[11.5px] text-accent" style={{ fontWeight: 650 }}>{t("mission.pipelineTemplateTitle")}</Text>
              <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t("mission.pipelineModeHint")}</Text>
            </View>
            <View class="flex-1 rounded-[8px] bg-surface-2 px-2.5 py-2" style={{ minWidth: 0 }}>
              <Text class="text-[11.5px] text-accent" style={{ fontWeight: 650 }}>{t("mission.autonomyLevelTitle")}</Text>
              <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t("settings.autonomy.levelDesc")}</Text>
            </View>
            <View class="flex-1 rounded-[8px] bg-surface-2 px-2.5 py-2" style={{ minWidth: 0 }}>
              <Text class="text-[11.5px] text-accent" style={{ fontWeight: 650 }}>{t("verify.verificationLevelsTitle")}</Text>
              <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t("settings.verifyScopeDesc")}</Text>
            </View>
          </View>

          <View class="flex-row items-center gap-1.5 border-b border-border pb-2">
            <TabButton active={tab() === "pipeline"} label={t("settings.pipelineGatesTitle")} onPress={() => tab.set("pipeline")} testID="concepts-tab-pipeline" />
            <TabButton active={tab() === "confirm"} label={t("settings.autonomyLabel")} onPress={() => tab.set("confirm")} testID="concepts-tab-confirm" />
            <TabButton active={tab() === "verify"} label={t("verify.levelsTitle")} onPress={() => tab.set("verify")} testID="concepts-tab-verify" />
          </View>

          <Scroll style={{ maxHeight: 396 }} fadingEdgeLength={{ end: 10 }} testID="team-concepts-scroll">
            <SwitchView identity={tab()} class="flex-col pb-1" style={{ minWidth: 0 }} testID="team-concepts-content">
              <If when={tab() === "pipeline"}>
                <View class="flex-col">
                  <Each of={PIPELINE_GUIDE} key={(p) => p.id}>
                    {(p) => (
                      <View
                        class={
                          "flex-row items-start gap-2.5 rounded-[8px] px-2.5 py-2 border-b border-border " +
                          (props.activePipeline && props.activePipeline() === p().id ? "bg-accent-weak" : "")
                        }
                      >
                        <View style={{ width: 44, flexShrink: 0 }}>
                          <Chip label={t(p().label)} tone={props.activePipeline && props.activePipeline() === p().id ? "accent" : "default"} />
                        </View>
                        <View class="flex-1 flex-col gap-[2px]" style={{ minWidth: 0 }}>
                          <Text class="font-mono text-[11.5px] text-foreground">{t(p().flow)}</Text>
                          <Text class="text-[11.5px] text-foreground" style={{ lineHeight: 16 }}>{t(p().summary)}</Text>
                          <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 15 }}>{t("common.bestForLabel", { bestFor: t(p().bestFor) })}</Text>
                        </View>
                      </View>
                    )}
                  </Each>
                  <View class="rounded-[8px] bg-surface-2 px-2.5 py-2 mt-2 flex-col gap-1.5">
                    <Text class="text-[11px] text-foreground" style={{ fontWeight: 600, lineHeight: 16 }}>{t("mission.gatesHowWorkLabel")}</Text>
                    <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t(GATE_FLOW_NOTE)}</Text>
                    <Text class="text-[11px] text-warning" style={{ lineHeight: 16 }}>{t(REDTEAM_GATE_NOTE)}</Text>
                  </View>
                </View>
              </If>

              <If when={tab() === "confirm"}>
                <View class="flex-col gap-2">
                  <Each of={CONFIRM_MODE_GUIDE} key={(c) => c.value}>
                    {(c) => (
                      <View class="flex-col gap-1 rounded-[8px] bg-surface-2 px-3 py-2">
                        <View class="flex-row items-center justify-between">
                          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t(c().title)}</Text>
                          <Chip label={t("settings.defaultAutonomy", { level: c().autoLevel })} tone="accent" />
                        </View>
                        <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t(c().desc)}</Text>
                      </View>
                    )}
                  </Each>
                  <Text class="text-[11px] text-muted-foreground mt-1">{t("settings.autonomyBehaviorNote")}</Text>
                  <Each of={AUTONOMY_GUIDE} key={(a) => a.level}>
                    {(a) => (
                      <View class="flex-col gap-[2px] border-b border-border py-1.5">
                        <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t(a().title)}</Text>
                        <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t(a().summary)}</Text>
                      </View>
                    )}
                  </Each>
                </View>
              </If>

              <If when={tab() === "verify"}>
                <View class="flex-col gap-1.5">
                  <View class="rounded-[8px] bg-surface-2 px-3 py-2.5 flex-col gap-2 border border-border">
                    <Text class="text-[11px] text-foreground" style={{ fontWeight: 600, lineHeight: 16 }}>{t("verify.requirementNoteTitle")}</Text>
                    <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t(TASK_VERIFY_NOTE_SHORT)}</Text>
                    <If when={!!props.onGoVerify}>
                      <Btn
                        variant="pill"
                        onPress={() => {
                          close();
                          if (props.onGoVerify) props.onGoVerify();
                        }}
                        testID="concepts-go-verify"
                      >
                        <Text class="text-[11.5px] text-foreground">{t("verify.goToVerifyHint")}</Text>
                      </Btn>
                    </If>
                  </View>
                  <Text class="text-[11px] text-muted-foreground pt-1">{t("verify.levelsHint")}</Text>
                  <Each of={VERIFY_LEVELS} key={(l) => l.value}>
                    {(l) => (
                      <View class="flex-row items-start gap-2.5 rounded-[8px] bg-surface-2 px-2.5 py-2">
                        <View class="rounded-[5px] bg-surface px-1.5 py-0.5 items-center" style={{ width: 32, flexShrink: 0 }}>
                          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 650 }}>{l().value}</Text>
                        </View>
                        <View class="flex-1 flex-col gap-[1px]" style={{ minWidth: 0 }}>
                          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t(l().shortTitle)}</Text>
                          <Text class="font-mono text-[10.5px] text-faint">{l().cap}</Text>
                          <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t(l().desc)}</Text>
                        </View>
                      </View>
                    )}
                  </Each>
                  <Text class="text-[10.5px] text-faint mt-1" style={{ lineHeight: 16 }}>{t(VERIFY_RULES_NOTE)}</Text>
                </View>
              </If>
            </SwitchView>
          </Scroll>
        </View>
      </View>
    </Popover>
  );
}

function TabButton(props: { active: boolean; label: string; onPress: () => void; testID: string }) {
  return (
    <Btn variant="pill" active={props.active} onPress={props.onPress} testID={props.testID}>
      <Text class={"text-[11.5px] " + (props.active ? "text-accent" : "text-foreground")}>{props.label}</Text>
    </Btn>
  );
}
