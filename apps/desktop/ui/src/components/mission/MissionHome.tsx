import { computed, Text, token, View, signal } from "nsh";
import type { InputRef } from "nsh";
import {
  StatusBadge,
  Button,
  Card,
  Item,
  ItemContent,
  ItemDescription,
  ItemMedia,
  ItemTitle,
  Separator,
} from "../../ui/shadcn";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import { missionStatusLabel, pipelineLabel, relativeTime } from "../../ui/format";
import { autonomyShortLabel, pipelineGuide } from "../../lib/teamConcepts";
import { Composer } from "../Composer";
import { EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN } from "../../ui/motion";
import { createEntryTracker } from "../../ui/motionEntry";
import { t } from "../../i18n";

export function MissionHome(props: { s: AppState }) {
  const s = props.s;
  const draft = signal("");
  const inputRef = signal<InputRef | undefined>(undefined);
  const pipeline = signal("quick");
  const list = () => s.missions();
  const track = createEntryTracker(s.settings().projectId || "", list().map((mission) => mission.id), true);
  const entries = computed(() => {
    const missions = list();
    return { missions, added: track(s.settings().projectId || "", missions.map((mission) => mission.id)) };
  });

  const supervisionLabel = () => {
    if (pipeline() === "quick") {
      return s.missionConfirmMode() === "strict" ? t("settings.confirmEachStep") : t("mission.autoExecute");
    }
    switch (s.missionConfirmMode()) {
      case "key":
        return t("settings.reviewPlanFirst");
      case "strict":
        return t("settings.confirmEachStep");
      default:
        return t("mission.autoExecute");
    }
  };
  const cycleSupervision = () => {
    const next =
      s.missionConfirmMode() === "auto" ? "key" : s.missionConfirmMode() === "key" ? "strict" : "auto";
    void s.setMissionConfirmMode(next);
  };
  const cyclePipeline = () => {
    const order = ["quick", "standard", "bugfix", "refactor", "full"];
    const idx = order.indexOf(pipeline());
    pipeline.set(order[(idx + 1) % order.length]);
  };

  const submit = () => {
    const text = draft().trim();
    if (!text) {
      s.setNotice(t("mission.goalPlaceholder"));
      return;
    }
    draft.set("");
    void s.createMission(text, pipeline(), undefined, s.missionConfirmMode());
  };

  return (
    <View class="flex-col flex-1" style={{ minHeight: 0 }}>
      <View class="flex-col px-6 pt-5 pb-3 gap-3" style={{ flexShrink: 0 }}>
        <View class="flex-row items-center gap-3">
          <View
            class="items-center justify-center rounded-[10px] bg-accent-weak"
            style={{ width: 34, height: 34, flexShrink: 0 }}
          >
            <Icon name="users" size={17} />
          </View>
          <View class="flex-col flex-1" style={{ minWidth: 0 }}>
            <Text class="text-[15px] text-foreground" style={{ fontWeight: 650, letterSpacing: -0.15 }}>
              {t("mission.teamWorkspaceTitle")}
            </Text>
            <Text class="text-[12px] text-muted-foreground mt-0.5">
              {t("mission.parallelSplitDesc")}
            </Text>
          </View>
          <SwitchView identity={list().length}><StatusBadge tone="neutral" label={t("mission.taskCountTasks", { count: list().length })} /></SwitchView>
        </View>

        <View class="flex-row items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            icon="git-branch"
            label={t("common.modeLabel", { mode: pipelineLabel(pipeline()) })}
            testID="mission-pipeline-cycle"
            onPress={cyclePipeline}
            class="rounded-[7px] bg-surface text-[12px]"
          />
          <Button
            variant="outline"
            size="sm"
            icon="settings"
            label={t("mission.supervisionLabel", { mode: supervisionLabel() })}
            testID="mission-supervision-cycle"
            onPress={cycleSupervision}
            class="rounded-[7px] bg-surface text-[12px]"
          />
          <SwitchView identity={pipeline()} class="flex-1">
          <Text testID="mission-pipeline-guide" class="text-[11.5px] text-muted-foreground ml-1">
            {pipelineGuide(pipeline()).summary}
          </Text>
          </SwitchView>
        </View>
      </View>

      <View class="flex-1 px-6 pb-3" style={{ minHeight: 0 }}>
        <If when={list().length === 0}>
          <Card class="rounded-[10px] border border-dashed border-border bg-surface py-10 flex-col items-center gap-2 shadow-none">
            <View class="text-faint">
              <Icon name="git-branch" size={22} />
            </View>
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
              {t("mission.noTeamTasks")}
            </Text>
            <Text class="text-[12px] text-muted-foreground">
              {t("mission.startGoalHint")}
            </Text>
          </Card>
        </If>
        <View class="flex-col gap-2">
          <Each of={entries().missions} key={(m) => m.id}>
            {(m, index) => {
              const dot = () =>
                m().status === "completed"
                  ? token("success")
                  : m().status === "failed" || m().status === "cancelled"
                  ? token("danger")
                  : m().attention === "failure"
                  ? token("danger")
                  : m().attention === "approval"
                  ? token("warning")
                  : m().status === "running"
                  ? token("primary")
                  : token("faint");
              return (
                <EntryView enabled={entries().added.has(m().id)} preset={CARD_IN} delay={index() * 30}>
                <View
                  testID={"mission-open-" + m().id}
                  role="button"
                  accessibilityLabel={t("mission.openTeamTask", { title: m().title })}
                  onPress={() => void s.openMission(m().id)}
                  class="rounded-[9px] transition duration-150 hover:bg-surface-2"
                >
                  <Item variant="outline" size="sm" class="rounded-[9px] bg-surface px-3.5 py-2.5">
                    <ItemMedia variant="icon" class="rounded-[7px] bg-surface-2">
                      <View class="rounded-full" style={{ width: 7, height: 7, backgroundColor: dot() }} />
                    </ItemMedia>
                    <ItemContent>
                      <ItemTitle title={m().title} class="text-[13px] text-foreground font-medium" />
                      <ItemDescription description={m().objective} class="text-[12px] text-muted-foreground truncate" />
                    </ItemContent>
                    <View class="flex-row items-center gap-2" style={{ flexShrink: 0 }}>
                      <Text class="text-[11px] text-faint">{pipelineLabel(m().pipeline)}</Text>
                      <SwitchView identity={missionStatusLabel(m())} testID={"mission-card-phase-" + m().id}>
                      <StatusBadge
                        tone={
                          m().status === "completed"
                            ? "success"
                            : m().status === "failed" || m().attention === "failure"
                            ? "danger"
                            : m().attention === "approval"
                            ? "warning"
                            : m().status === "running"
                            ? "brand"
                            : "neutral"
                        }
                        label={missionStatusLabel(m())}
                      />
                      </SwitchView>
                      <Text class="text-[11px] text-faint ml-1 whitespace-nowrap">{`${autonomyShortLabel(m().autonomy)} · ${relativeTime(m().updatedAt)}`}</Text>
                    </View>
                  </Item>
                </View>
                </EntryView>
              );
            }}
          </Each>
        </View>
      </View>

      <Composer
        s={s}
        draft={draft}
        inputRef={inputRef}
        placeholder={t("composer.teamGoalPlaceholder")}
        submitLabel={t("action.runTeamTask")}
        submitIcon="send"
        busy={() => false}
        onSend={submit}
        model={s.model}
        onModelChange={s.setModel}
        agent={s.agent}
        onAgentChange={s.setAgent}
        thinking={s.thinkingLevel}
        onThinkingChange={s.setThinkingLevel}
        policy={s.approvalPolicy}
        onPolicyChange={(v) => void s.setApprovalPolicy(v)}
        locked={() => false}
        attachments={{
          list: s.attachments,
          remove: s.removeAttachment,
          pickFiles: s.pickFiles,
          pickImages: s.pickImages,
          pasteClipboard: s.pasteClipboard,
          handlePaste: s.handlePaste,
        }}
        idPrefix="mission-"
      />
    </View>
  );
}
