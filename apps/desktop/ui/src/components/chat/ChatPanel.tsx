import { computed, effect, Scroll, signal, Text, View } from "nsh";
import type { InputRef, ScrollRef } from "nsh";
import { Card } from "../../ui/shadcn";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import { statusLabel, statusTone, strategyLabel } from "../../ui/format";
import { NoticeBar, PageContent, PageHeader, PageView } from "../../ui/page";
import { Btn, Chip, IconBtn } from "../../ui/primitives";
import { Composer } from "../Composer";
import { MissionApprovalDock, MissionDiagnostics } from "../mission/MissionDetailView";
import { MissionControls } from "../mission/MissionView";
import { ExecutionChoice } from "./ExecutionChoice";
import { ProjectCard } from "../project/ProjectCard";
import { ChatTurn } from "./ChatTurn";
import { PendingInteractionDock } from "./PendingInteractionDock";
import { QueuedFollowUp } from "./QueuedFollowUp";
import { Disclosure } from "../../ui/Disclosure";
import { createEntryTracker } from "../../ui/motionEntry";
import { t, msgKey } from "../../i18n";

const SUGGESTION_CARDS = [
  { label: msgKey("onboarding.fixBugOption"), prompt: "修复一个 Bug：", icon: "circle-alert", hint: msgKey("mission.findRootCauseStep"), testID: "suggest-fix" },
  { label: msgKey("onboarding.addFeatureOption"), prompt: "增加一个功能：", icon: "sparkles", hint: msgKey("mission.fullImplDesc"), testID: "suggest-feature" },
  { label: msgKey("common.refactorModule"), prompt: "重构某个模块：", icon: "git-branch", hint: msgKey("mission.splitAndTestAction"), testID: "suggest-refactor" },
  { label: msgKey("action.explainCode"), prompt: "解释这段代码：", icon: "code", hint: msgKey("graph.structureWalkthroughDesc"), testID: "suggest-explain" },
];
const SUGGESTION_ROWS = [SUGGESTION_CARDS.slice(0, 2), SUGGESTION_CARDS.slice(2, 4)];

export function ChatPanel(props: { state: AppState }) {
  const s = props.state;
  const inputRef = signal<InputRef>();
  const diagnostics = signal<string | null>(null);
  const working = () => s.busy() || !!s.activeDelegation();
  const scrollRef = signal<ScrollRef>();
  const autoScroll = signal(true);
  const viewKey = () => (s.settings().projectId || "") + ":" + (s.threadId() || s.selectedRun() || "draft");
  let lastView = viewKey();
  let lastExpanded: Record<string, boolean> = {};
  const trackQueue = createEntryTracker(viewKey(), s.followUps().map((item) => item.id));
  const queueEntries = computed(() => {
    const list = s.followUps();
    return { list, added: trackQueue(viewKey(), list.map((item) => item.id)) };
  });
  const trackEntries = createEntryTracker(viewKey(), s.turns().map((turn) => turn.id));
  const entries = computed(() => {
    const turns = s.turns();
    const inserted = trackEntries(viewKey(), turns.map((turn) => turn.id));
    const added = new Set(turns.filter((turn) => turn.live && turn.runId === null && inserted.has(turn.id)).map((turn) => turn.id));
    return { turns, added };
  });

  effect(() => {
    const list = s.turns();
    const view = viewKey();
    let shouldAutoScroll = false;
    if (view !== lastView) {
      lastView = view;
      shouldAutoScroll = true;
    }
    s.followUps().length;
    if (s.activeDelegation()) {
      s.missionDetail()?.lastSeq;
      s.missionTrace().length;
    }
    const expanded = s.expandedTools();
    if (expanded !== lastExpanded) {
      // Reveal newly expanded detail in the latest turn; leave history browsing alone.
      const latest = list[list.length - 1];
      if (latest && Object.keys(expanded).some((key) => key.startsWith(latest.id + ":") && expanded[key])) {
        shouldAutoScroll = true;
      }
      lastExpanded = expanded;
    }
    const lv = s.live();
    if (lv) {
      // track streaming changes so the thread follows the tail
      lv.text.length;
      lv.tools.length;
      const segments = lv.segments || [];
      for (const seg of segments) {
        if (seg.type === "text" || seg.type === "thinking") seg.text.length;
      }
    }
    const hasContent = list.length > 0 || s.busy() || lv !== null;
    if (!hasContent) return;
    const follow = shouldAutoScroll || autoScroll();
    if (shouldAutoScroll) {
      const timer = setTimeout(() => {
        autoScroll.set(true);
        scrollRef()?.scrollToEnd({ animated: false });
      }, 0);
      return () => clearTimeout(timer);
    }
    if (follow) scrollRef()?.scrollToEnd({ animated: false });
  });

  const parseLeadingSkills = (raw: string): { ids: string[]; rest: string } => {
    const availableSkills = s.skills();
    const ids: string[] = [];
    let rest = raw.trim();
    while (rest.startsWith("/") && ids.length < 8) {
      const match = rest.match(/^\/([A-Za-z0-9_-]+)(?:\s+|$)/);
      if (!match) break;
      const id = match[1];
      if (!availableSkills.some((skill) => skill.id === id)) break;
      ids.push(id);
      rest = rest.slice(match[0].length).trimStart();
    }
    return { ids, rest };
  };

  const doSend = () => {
    const command = s.draft().trim();
    if (command === "/compact") {
      s.draft.set("");
      void s.compactContext();
      return;
    }
    if (command === "/new") {
      s.draft.set("");
      s.newTask();
      return;
    }
    if (command === "/stop") {
      s.draft.set("");
      if (s.busy()) void s.cancel();
      else if (s.activeDelegation()) void s.cancelMission();
      return;
    }
    const { ids: skillIds, rest } = parseLeadingSkills(command);
    if (skillIds.length > 0) {
      if (!rest) {
        s.setNotice(t("chat.skillTaskHint", { skill: skillIds[0] }));
        return;
      }
      s.draft.set("");
      autoScroll.set(true);
      void s.send(rest, skillIds);
      return;
    }
    if (command.startsWith("/") && !command.includes(" ")) {
      s.setNotice(t("error.unknownCommand", { command }));
      return;
    }
    autoScroll.set(true);
    void s.send();
  };

  const queueDraft = () => {
    const { ids, rest } = parseLeadingSkills(s.draft());
    if (ids.length > 0) {
      if (!rest) {
        s.setNotice(t("skills.taskDescriptionRequired"));
        return;
      }
      s.draft.set(rest);
      s.queueFollowUp(ids);
      return;
    }
    s.queueFollowUp();
  };

  const suggest = (prompt: string) => {
    s.draft.set(prompt);
    inputRef()?.focus();
  };

  const title = () => {
    const list = s.turns();
    if (list.length > 0) return list[0].prompt;
    if (s.runMeta() && s.runMeta()!.request) return s.runMeta()!.request || t("action.newTask");
    return t("action.newTask");
  };

  const headerStatus = () => {
    if (s.activeDelegation()) return s.activeDelegation()!.status;
    if (s.live() && s.live()!.pendingApproval) return "waiting_approval";
    if (s.busy()) return "executing";
    if (s.selectedRun()) return s.runMeta()?.status || "completed";
    return "idle";
  };
  const headerStatusLabel = () => (headerStatus() === "idle" ? t("status.ready") : statusLabel(headerStatus()));
  const strategy = () => strategyLabel(s.runMeta()?.strategy || "focused");
  const contextUsage = () => (s.live() && s.live()!.contextUsage ? s.live()!.contextUsage : s.contextUsage());
  const contextLabel = () => {
    const cu = contextUsage();
    if (!cu || !cu.contextWindow) return "";
    if (cu.tokens === null || cu.tokens === undefined) return t("chat.contextCompactedLabel");
    const pct = cu.percent !== null && cu.percent !== undefined ? cu.percent : (cu.tokens / cu.contextWindow) * 100;
    return t("chat.contextUsagePct", { pct: Math.round(pct) });
  };
  const contextTone = () => {
    const cu = contextUsage();
    if (!cu || cu.tokens === null || cu.tokens === undefined || !cu.contextWindow) return "text-muted-foreground";
    const pct = cu.percent !== null && cu.percent !== undefined ? cu.percent : (cu.tokens / cu.contextWindow) * 100;
    if (pct >= 90) return "text-danger";
    if (pct >= 75) return "text-warning";
    return "text-muted-foreground";
  };
  const INTERRUPTED = ["executing", "verifying", "recovering", "paused", "created"];
  const interrupted = () => {
    if (working()) return null;
    // The child may have finished independently after a host restart.
    if (s.runMeta()?.missionId && s.missionDetail()?.id === s.runMeta()?.missionId) return null;
    const meta = s.runMeta();
    if (!meta || !meta.id || !INTERRUPTED.includes(meta.status)) return null;
    return meta;
  };

  return (
    <PageView>
      <PageHeader>
        <Text class="text-[13px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>
          {title()}
        </Text>
        <If when={contextLabel() !== ""}>
          <Btn
            variant="pill"
            disabled={working()}
            onPress={() => void s.compactContext()}
            accessibilityLabel={t("chat.contextUsageCompactHint")}
            testID="context-compact"
            style={{ height: 26 }}
          >
            <Text class={"text-[11px] " + contextTone()} style={{ fontWeight: 550 }}>{contextLabel()}</Text>
          </Btn>
        </If>
        <If when={!!s.missionDetail()?.runId}>
          <MissionControls s={s} mission={s.missionDetail()!} />
          <IconBtn name="sliders-horizontal" label={t("common.detailsDiagnostics")} size={14}
            testID="mission-diagnostics" onPress={() => diagnostics.set(s.selectedMissionId())} />
        </If>
        <Chip label={s.activeDelegation() ? t("common.team") : strategy()} tone="accent" />
        <Chip label={headerStatusLabel()} tone={statusTone(headerStatus())} />
        <If when={!!(s.threadId() || s.selectedRun())}>
          <IconBtn
            name="file"
            label={t("action.exportTask")}
            size={15}
            onPress={() => void s.openExport((s.threadId() || s.selectedRun()) as string)}
            testID="export-task"
          />
        </If>
        <IconBtn
          name="panel-left"
          label={t("action.toggleTaskPanel")}
          size={15}
          onPress={() => s.toggleRightPanel("chat")}
          testID="toggle-inspector"
        />
      </PageHeader>

      <NoticeBar message={() => s.notice()} />

      <If when={interrupted() !== null}>
        <View class="flex-row items-center gap-2 border-b border-warning bg-warning-weak px-4 py-2">
          <View class="text-warning">
            <Icon name="circle-alert" size={13} />
          </View>
          <Text class="text-[12px] text-warning flex-1">
            {t("mission.runInterruptedHint", { status: statusLabel(interrupted()!.status) })}
          </Text>
          <Btn variant="pill" onPress={() => void s.resumeInterrupted()} testID="resume-interrupted">
            <Icon name="play" size={11} />
            <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>{t("action.resumeTask")}</Text>
          </Btn>
        </View>
      </If>

      <Scroll
        ref={scrollRef}
        class="flex-1"
        style={{ minHeight: 0 }}
        onScrollDragStart={() => autoScroll.set(false)}
      >
        <PageContent gap={16} selectable={true}>
          <If when={s.turns().length === 0 && !s.busy()}>
            <View class="flex-col items-center px-4" style={{ width: "100%", maxWidth: 620, alignSelf: "center", paddingTop: s.project() ? 12 : 36 }}>
              <If when={!s.project()}>
                <View
                  class="items-center justify-center rounded-[12px] mb-3.5 border border-border bg-surface"
                  style={{ width: 42, height: 42 }}
                >
                  <View class="text-accent">
                    <Icon name="sparkles" size={20} />
                  </View>
                </View>
              </If>
              <Text class="text-[21px] text-foreground" style={{ fontWeight: 680, letterSpacing: -0.45 }}>
                {t("chat.welcomePrompt")}
              </Text>
              <If when={!!s.project()} else={
                <Text class="text-[12.5px] text-muted-foreground text-center mt-1.5" style={{ lineHeight: 20 }}>
                  {t("onboarding.pickProjectDesc")}
                </Text>
              }>
                <ProjectCard state={s} describe={() => suggest(s.draft() || t("project.createPrompt"))} />
              </If>

              <View class="flex-col gap-2.5 pt-5" style={{ width: "100%" }}>
                <Each of={SUGGESTION_ROWS} key={(row) => row[0].label}>
                  {(row) => (
                    <View class="flex-row gap-2.5 justify-center">
                      <Each of={row()} key={(x) => x.label}>
                        {(item) => (
                          <Card
                            class="rounded-[9px] border border-border bg-surface transition duration-150 hover:border-accent flex-1"
                            style={{ minWidth: 0, overflow: "hidden" }}
                          >
                            <View
                              onPress={() => suggest(item().prompt)}
                              role="button"
                              accessibilityLabel={t(item().label)}
                              testID={item().testID}
                              class="flex-row items-center gap-2.5 px-3 py-2.5 hover:bg-surface-2 transition duration-150"
                            >
                              <View
                                class="items-center justify-center rounded-[7px] bg-surface-2 text-accent"
                                style={{ width: 26, height: 26, flexShrink: 0 }}
                              >
                                <Icon name={item().icon} size={14} />
                              </View>
                              <View class="flex-col flex-1" style={{ minWidth: 0 }}>
                                <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>{t(item().label)}</Text>
                                <Text class="text-[11px] text-muted-foreground truncate">{t(item().hint)}</Text>
                              </View>
                            </View>
                          </Card>
                        )}
                      </Each>
                    </View>
                  )}
                </Each>
              </View>

              <Btn variant="pill" class="mt-5" onPress={() => s.openOnboarding()} testID="onboarding-open-empty">
                <Icon name="sparkles" size={12} />
                <Text class="text-[11.5px] text-muted-foreground ml-1">{t("action.viewOnboarding")}</Text>
              </Btn>
            </View>
          </If>

          <Each of={entries().turns} key={(t) => t.id}>
            {(turn) => <ChatTurn s={s} turn={() => turn()} animateEntry={entries().added.has(turn().id)} />}
          </Each>

          <Disclosure open={queueEntries().list.length > 0} testID="followup-queue-reveal" content={
            <View class="flex-col gap-4">
              <Each of={queueEntries().list} key={(item) => item.id}>
                {(item, index) => <QueuedFollowUp item={() => item()} animateEntry={queueEntries().added.has(item().id)} delay={index() * 40} onRemove={() => s.removeFollowUp(item().id)} />}
              </Each>
            </View>
          } />
        </PageContent>
      </Scroll>

      <View class="relative" style={{ flexShrink: 0, overflow: "visible", zIndex: 15 }}>
        <If when={!working()}><ExecutionChoice s={s} /></If>
        <Composer
          s={s}
          draft={s.draft}
          inputRef={inputRef}
          placeholder={working() ? t("chat.followUpPlaceholder") : s.executionMode() === "team"
            ? t("composer.teamGoalPlaceholder") : t("composer.taskPlaceholder")}
          busy={working}
          canStop={true}
          onSend={() => doSend()}
          onQueue={() => queueDraft()}
          onStop={() => s.busy() ? void s.cancel() : void s.cancelMission()}
          extraFooterActions={() => (
            <If when={!!s.activeDelegation() && !!s.draft().trim() && !s.attachments().length}>
              <Btn variant="pill" onPress={() => void s.steerDelegation()} testID="steer-team">
                <Text class="text-[12px] text-foreground">{t("chat.steerTeam")}</Text>
              </Btn>
            </If>
          )}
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
        />
        <PendingInteractionDock s={s} />
        <If when={!!s.activeDelegation()}>
          <MissionApprovalDock s={s} mission={s.activeDelegation()!} />
        </If>
      </View>
      <If when={!!s.missionDetail()?.runId && diagnostics() === s.selectedMissionId()}>
        <MissionDiagnostics s={s} mission={s.missionDetail()!} diagnosticsOpen={true} onCloseDiagnostics={() => diagnostics.set(null)} />
      </If>
    </PageView>
  );
}

