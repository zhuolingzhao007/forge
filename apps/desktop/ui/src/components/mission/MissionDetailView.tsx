import { cleanup, computed, effect, Scroll, Text, token, View, signal } from "nsh";
import type { InputRef, ScrollRef } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { MissionDetail, MissionTraceItem } from "../../types";
import {
  activeTasks,
  buildTeamSegments,
  changedFilesOf,
  confirmModeLabel,
  confirmModeOf,
  formatCostUsd,
  formatTokens,
  mergedTasks,
  progressText,
  traceToSteps,
  type TeamSegment,
} from "../../lib/timeline";
import { gateNameLabel, missionStatusLabel, pipelineLabel, relativeTime, stageKindLabel, statusLabel } from "../../ui/format";
import { missionApprovalItems } from "../../lib/approvalReview";
import { MarkdownText } from "../../ui/markdown";
import { Btn, Chip } from "../../ui/primitives";
import { StageStepper, StatusBadge } from "../../ui/shadcn";
import { Composer } from "../Composer";
import { FlowBlocks } from "../timeline/FlowBlocks";
import { ApprovalReviewPanel } from "../timeline/ApprovalReviewPanel";
import { OutcomeCard } from "../timeline/OutcomeCard";
import { WorkerPanel } from "../timeline/WorkerPanel";
import { Disclosure } from "../../ui/Disclosure";
import { AnimatedIcon, EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, PANEL_IN } from "../../ui/motion";
import { createEntryTracker } from "../../ui/motionEntry";
import { t } from "../../i18n";
import { CONVERSATION_COLUMN_GUTTER, CONVERSATION_COLUMN_OUTER_WIDTH, CONVERSATION_COLUMN_WIDTH } from "../../lib/conversationLayout";

export function MissionDetailView(props: { s: AppState; mission: MissionDetail; onCloseDiagnostics?: () => void; diagnosticsOpen?: boolean }) {
  const s = props.s;
  const m = () => props.mission;
  const status = () => m().status;
  const messageDraft = signal("");
  const messageInputRef = signal<InputRef | undefined>(undefined);
  const scrollRef = signal<ScrollRef | undefined>(undefined);
  const autoScroll = signal(true);
  let scrollMission = m().id;
  let lastScrollKey = "";
  let scrollTimer: ReturnType<typeof setTimeout> | undefined;
  cleanup(() => { if (scrollTimer !== undefined) clearTimeout(scrollTimer); });
  effect(() => {
    const id = m().id;
    const signature = id + ":" + s.missionTrace().length + ":" + m().tasks.length + ":" + m().attempts.map((attempt) => attempt.status).join(",");
    if (id !== scrollMission) {
      scrollMission = id;
      autoScroll.set(true);
    }
    if (signature === lastScrollKey) return;
    lastScrollKey = signature;
    if (scrollTimer !== undefined) clearTimeout(scrollTimer);
    if (!autoScroll()) return;
    scrollTimer = setTimeout(() => {
      if (autoScroll() && m().id === id) scrollRef()?.scrollToEnd({ animated: false });
    }, 20);
  });

  const sendMessage = () => {
    const text = messageDraft().trim();
    if (!text) return;
    autoScroll.set(true);
    messageDraft.set("");
    void s.sendMissionMessage(text);
  };

  const composerPlaceholder = () => {
    if (status() === "running") {
      if (m().stages.some((st) => st.kind === "plan" && st.status === "gating")) {
        return t("chat.revisePlanPlaceholder");
      }
      return t("mission.followUpPlaceholder");
    }
    if (status() === "completed" || status() === "failed" || status() === "cancelled") {
      return t("chat.incrementalRequestPlaceholder");
    }
    if (status() === "paused") return t("chat.adjustmentPlaceholder");
    return t("mission.teamGoalPlaceholder");
  };

  return (
    <View class="flex-col flex-1 bg-background" style={{ minHeight: 0, minWidth: 0, position: "relative" }}>
      <MissionStatus s={s} mission={m()} />

      {/* Scrollable conversation stream */}
      <View class="flex-1 flex-col" style={{ minHeight: 0 }}>
        <Scroll ref={scrollRef} onScrollDragStart={() => autoScroll.set(false)} testID="mission-conversation-scroll" class="flex-1" style={{ minHeight: 0 }}>
          <View class="flex-col gap-4 w-full px-4 pt-4 pb-6" style={{ maxWidth: CONVERSATION_COLUMN_OUTER_WIDTH, alignSelf: "center" }}>
            <MissionTimeline s={s} mission={m()} />
          </View>
        </Scroll>
      </View>

      {/* Bottom zone: Composer always mounted, approval overlay covers it at bottom */}
      <View class="relative" style={{ flexShrink: 0, overflow: "visible", zIndex: 20 }}>
        <Composer
          s={s}
          draft={messageDraft}
          onDraftChange={messageDraft.set}
          inputRef={messageInputRef}
          placeholder={composerPlaceholder()}
          submitLabel={t("action.send")}
          submitIcon="send"
          busy={() => false}
          onSend={sendMessage}
          model={s.model}
          onModelChange={s.setModel}
          agent={s.agent}
          onAgentChange={s.setAgent}
          thinking={s.thinkingLevel}
          onThinkingChange={s.setThinkingLevel}
          policy={s.approvalPolicy}
          onPolicyChange={(v) => void s.setApprovalPolicy(v)}
          locked={() => false}
          projectFixed={() => true}
          attachments={{
            list: s.attachments,
            remove: s.removeAttachment,
            pickFiles: s.pickFiles,
            pickImages: s.pickImages,
            pasteClipboard: s.pasteClipboard,
            handlePaste: s.handlePaste,
          }}
          idPrefix="mission-msg-"
        />
        <MissionApprovalDock s={s} mission={m()} />
      </View>

      <MissionDiagnostics s={s} mission={m()} diagnosticsOpen={props.diagnosticsOpen} onCloseDiagnostics={props.onCloseDiagnostics} />
    </View>
  );
}

type MissionProps = { s: AppState; mission: MissionDetail };

export function MissionStatus(props: MissionProps) {
  const m = () => props.mission;
  const status = () => m().status;
  const stagesView = () => {
    // Only stages for the current flow (not stale)
    return m().stages.filter((st) => st.status !== "stale");
  };

  const mergedCount = () => mergedTasks(activeTasks(m())).length;
  const totalTasks = () => activeTasks(m()).length;

  const elapsedText = () => {
    const start = m().createdAt;
    if (!start) return "";
    let end = m().status === "running" ? Date.now() : (m().finishedAt || m().updatedAt || start);
    if (end < start) end = start;
    const sec = Math.max(0, Math.round((end - start) / 1000));
    if (sec < 60) return `${sec}s`;
    if (sec < 3600) return `${Math.floor(sec / 60)}m ${sec % 60}s`;
    return `${(sec / 3600).toFixed(1)}h`;
  };

  const spentTokens = () => {
    const ledger = m().budgetLedger;
    if (ledger && ledger.spentTokens) return ledger.spentTokens;
    return m().attempts.reduce((sum, a) => sum + (a.tokens || 0), 0);
  };
  const spentCost = () => {
    const ledger = m().budgetLedger;
    if (ledger && ledger.spentCostUsd) return ledger.spentCostUsd;
    return m().attempts.reduce((sum, a) => sum + (a.cost || 0), 0);
  };

  return (
    <View class="flex-col items-center border-b border-border bg-surface shrink-0">
      <View class="flex-row items-center gap-3 flex-wrap w-full px-4 py-2" style={{ maxWidth: CONVERSATION_COLUMN_OUTER_WIDTH }}>
        <SwitchView identity={missionStatusLabel(m())} testID="mission-status-motion">
          <StatusBadge
            label={missionStatusLabel(m())}
            tone={m().attention === "failure" || status() === "failed" ? "danger" : m().attention === "approval" ? "warning" : status() === "completed" ? "success" : status() === "running" ? "brand" : "neutral"}
            dot={status() === "running"}
          />
        </SwitchView>
        <StageStepper
          steps={() =>
            stagesView().map((st) => {
              const base = stageKindLabel(st.kind);
              const label =
                st.kind === "implement" && totalTasks() > 0 && st.status !== "passed"
                  ? `${base} ${mergedCount()}/${totalTasks()}`
                  : base;
              const stepStatus =
                st.status === "passed"
                  ? "passed"
                  : st.status === "running" || st.status === "gating"
                  ? "current"
                  : st.status === "failed"
                  ? "failed"
                  : "pending";
              return { id: st.id, label, status: stepStatus };
            })
          }
        />
        <View class="flex-1" />
        <SwitchView identity={status() + ":" + mergedCount() + ":" + totalTasks()} testID="mission-stats-motion">
          <Text class="text-xs text-muted-foreground whitespace-nowrap shrink-0">
            {status() === "completed" ? t("time.elapsedValue", { time: elapsedText() }) : elapsedText()}
            {spentTokens() > 0 ? " · " + formatTokens(spentTokens()) : ""}
            {spentCost() > 0 ? " · " + formatCostUsd(spentCost()) : ""}
          </Text>
        </SwitchView>
      </View>
    </View>
  );
}

export function MissionTimeline(props: MissionProps) {
  const s = props.s;
  const m = () => props.mission;
  const status = () => m().status;
  const expanded = signal<Record<string, boolean>>({});
  const getExpanded = (key: string) => expanded()[key];
  const setExpanded = (key: string, value: boolean) => expanded.update((map) => ({ ...map, [key]: value }));

  const segments = () => {
    const list = buildTeamSegments(m(), s.missionTrace(), s.missionAttemptTools());
    return m().runId ? list.filter((segment) => segment.key !== "objective") : list;
  };
  const trackSegments = createEntryTracker(m().id, segments().map((segment) => segment.key), true);
  const segmentEntries = computed(() => {
    const list = segments();
    return { list, added: trackSegments(m().id, list.map((segment) => segment.key)) };
  });
  let outcomeMission = m().id;
  let outcomeStatus = status();
  const newlyFinished = computed(() => {
    const id = m().id;
    const next = status();
    const animate = id === outcomeMission && next !== outcomeStatus && ["running", "draft", "paused"].includes(outcomeStatus);
    outcomeMission = id;
    outcomeStatus = next;
    return animate;
  });
  effect(() => { newlyFinished(); });

  const outcomeSummary = () => {
    const done = activeTasks(m()).filter((t) => t.status === "merged");
    const files = changedFilesOf(m().attempts, done);
    const lines = done
      .map((t) => {
        const att = m().attempts.filter((a) => a.taskId === t.id).slice(-1)[0];
        return att?.summary ? `- ${t.card.objective.slice(0, 28)}：${att.summary.slice(0, 110).replace(/\n/g, " ")}` : "";
      })
      .filter(Boolean)
      .slice(-3);
    if (status() === "completed") {
      return files.length > 0 ? (t("project.filesReady", { count: files.length }) + "\n" + lines.join("\n")).trim() : t("status.allTasksMerged");
    }
    if (status() === "failed") {
      const lastEventReason = m().gates.find((g) => g.status === "failed" && g.result);
      const triage = (m().triage || []).slice(-1)[0];
      return triage?.action || m().pauseReason || (lastEventReason ? gateFailureText(lastEventReason.result) : t("mission.failureRecoveryHint"));
    }
    if (status() === "cancelled") return t("mission.taskStoppedHint");
    return m().pauseReason || "";
  };

  return (
    <View class="flex-col gap-5" style={{ minWidth: 0 }}>
      <If when={!!m().forkVariant && !!m().parentId}>
        <View class="flex-row items-center gap-2 flex-wrap">
          <Chip label={t("lab.forkVariant", { variant: m().forkVariant || "" })} tone="accent" />
          <Btn variant="pill" onPress={() => void s.adoptFork(m().id)} testID="mission-adopt-fork">
            <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>{t("mission.adoptToParent")}</Text>
          </Btn>
        </View>
      </If>

      <Each of={segmentEntries().list} key={(seg) => seg.key}>
        {(seg, index) => <EntryView enabled={segmentEntries().added.has(seg().key)} preset={CARD_IN} delay={index() * 30}><TeamSegmentView seg={seg()} m={m} s={s} getExpanded={getExpanded} setExpanded={setExpanded} /></EntryView>}
      </Each>

      {/* Status banners for cancelled / paused / failed */}
      <If when={status() === "cancelled" || status() === "paused"}>
        <EntryView enabled={newlyFinished()} preset={CARD_IN}>
        <OutcomeCard
          status={status() === "cancelled" ? "cancelled" : "paused"}
          title={() => (status() === "cancelled" ? t("status.cancelled") : t("status.paused"))}
          summary={outcomeSummary}
          files={() => []}
        />
        </EntryView>
      </If>

      <If when={status() === "failed"}>
        <EntryView enabled={newlyFinished()} preset={CARD_IN}>
        <OutcomeCard
          status="failed"
          title={() => t("status.taskNotCompleted")}
          summary={outcomeSummary}
          files={() => []}
        />
        </EntryView>
      </If>

      <If when={status() === "completed"}>
        <EntryView enabled={newlyFinished()} preset={CARD_IN}>
        <OutcomeCard
          status="completed"
          title={() => t("status.delivered")}
          summary={outcomeSummary}
          files={() => changedFilesOf(m().attempts, activeTasks(m()))}
          onOpenFile={(path) => void s.openFileReview(path)}
          testID="mission-outcome"
        />
        </EntryView>
      </If>
    </View>
  );
}

export function MissionApprovalDock(props: MissionProps) {
  const s = props.s;
  const m = () => props.mission;
  const status = () => m().status;
  const approvalCollapsed = signal(false);
  const hasPendingApprovals = () => status() === "running" && missionApprovalItems(m()).length > 0;
  const pendingCount = () => m().inbox.filter((i) => i.status === "open").length;

  return (
    <View class="absolute left-0 right-0 top-0 bottom-0" style={{ pointerEvents: "box-none", zIndex: 30 }}>
      <If when={hasPendingApprovals() && approvalCollapsed()}>
        <View class="absolute left-0 right-0 items-center" style={{ bottom: 16, pointerEvents: "box-none" }}>
          <View style={{ pointerEvents: "auto" }}>
            <Btn variant="primary" onPress={() => approvalCollapsed.set(false)} testID="mission-approval-reopen">
              <Icon name="shield-check" size={13} />
              <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 600 }}>
                {t("common.expandItemsHint", { count: pendingCount(), label: m().attention === "failure" ? t("status.needsAttention") : t("status.awaitingConfirmationTitle") })}
              </Text>
            </Btn>
          </View>
        </View>
      </If>

      <If when={hasPendingApprovals() && !approvalCollapsed()}>
        <View
          class="absolute left-0 right-0 bottom-0 items-center"
          style={{
            paddingLeft: CONVERSATION_COLUMN_GUTTER,
            paddingRight: CONVERSATION_COLUMN_GUTTER,
            paddingBottom: 8,
            zIndex: 30,
            pointerEvents: "auto",
          }}
        >
          <EntryView preset={CARD_IN} style={{ width: "100%", maxWidth: CONVERSATION_COLUMN_WIDTH, minWidth: 0 }}>
            <ApprovalReviewPanel
              s={s}
              mission={m}
              onClose={() => approvalCollapsed.set(true)}
              onSetConfirmMode={(mode) => void s.setMissionConfirmMode(mode)}
            />
          </EntryView>
        </View>
      </If>
    </View>
  );
}

export function MissionDiagnostics(props: MissionProps & { onCloseDiagnostics?: () => void; diagnosticsOpen?: boolean }) {
  const s = props.s;
  const m = () => props.mission;
  const status = () => m().status;
  const drawerOpen = () => props.diagnosticsOpen === true;
  const diagnosticsTab = signal<"events" | "gates">("events");
  return (
    <If when={drawerOpen()}>
      <EntryView preset={PANEL_IN}
        class="flex-col bg-surface border-l border-border"
        style={{ position: "absolute", top: 0, bottom: 0, right: 0, width: 360, zIndex: 30 }}
      >
        <View class="flex-row items-center justify-between px-4 py-3 border-b border-border" style={{ flexShrink: 0 }}>
          <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>{t("common.detailsDiagnostics")}</Text>
          <Btn variant="icon-sm" onPress={() => props.onCloseDiagnostics?.()} accessibilityLabel={t("action.closeDetails")}>
            <Icon name="x" size={14} />
          </Btn>
        </View>
        <Scroll class="flex-1" style={{ minHeight: 0 }}>
          <View class="flex-col gap-4 p-4">
            <View class="flex-col gap-2">
              <Text class="text-[11.5px] text-faint" style={{ fontWeight: 600 }}>{t("common.commonActions")}</Text>
              <View class="flex-row flex-wrap gap-2">
                <Btn variant="pill" onPress={() => void s.refreshActiveMission()} testID="mission-refresh">
                  <Text class="text-[11.5px] text-foreground">{t("action.refresh")}</Text>
                </Btn>
                <If when={!m().runId}>
                  <Btn variant="pill" onPress={() => void s.forkMission()} testID="mission-fork">
                    <Text class="text-[11.5px] text-foreground">{t("mission.forkCompare")}</Text>
                  </Btn>
                  <Btn variant="pill" onPress={() => void s.askDeleteMission(m())} testID="mission-delete-drawer">
                    <Text class="text-[11.5px] text-danger">{t("action.deleteTask")}</Text>
                  </Btn>
                  <If when={status() === "completed" || status() === "failed" || status() === "cancelled"}>
                    <Btn variant="pill" onPress={() => void s.archiveMission()} testID="mission-archive">
                      <Text class="text-[11.5px] text-foreground">{t("action.archiveTask")}</Text>
                    </Btn>
                  </If>
                </If>
              </View>
            </View>

            <View class="flex-col gap-2">
              <Text class="text-[11.5px] text-faint" style={{ fontWeight: 600 }}>{t("mission.stagesRollbackTitle")}</Text>
              <Each of={m().stages} key={(st) => st.id}>
                {(st) => (
                  <View class="flex-row items-center gap-2 py-1">
                    <Text class="text-[12px] text-foreground flex-1">{stageKindLabel(st().kind)}</Text>
                    <Chip label={statusLabel(st().status)} />
                    <If when={st().status === "passed" && (!m().runId || status() === "paused")}>
                      <Btn variant="pill" onPress={() => void s.rollbackMission(st().id)} testID={"mission-rollback-" + st().id}>
                        <Text class="text-[11px] text-muted-foreground">{t("action.rollbackToHere")}</Text>
                      </Btn>
                    </If>
                  </View>
                )}
              </Each>
            </View>

            <If when={(m().blackboard || []).length > 0}>
              <View class="flex-col gap-1.5">
                <Text class="text-[11.5px] text-faint" style={{ fontWeight: 600 }}>{t("mission.sharedConventions")}</Text>
                <Each of={(m().blackboard || []).slice(-6)} key={(b) => b.id}>
                  {(b) => (
                    <View class="rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
                      <Text class="font-mono text-[11px] text-accent">{b().key}</Text>
                      <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>
                        {blackboardSummary(b().value)}
                      </Text>
                    </View>
                  )}
                </Each>
              </View>
            </If>

            <View class="flex-row items-center gap-2">
              <Btn variant="pill" active={diagnosticsTab() === "events"} onPress={() => diagnosticsTab.set("events")}>
                <Text class="text-[11.5px] text-foreground">{t("chat.rawEvents", { count: s.missionEvents().length })}</Text>
              </Btn>
              <Btn variant="pill" active={diagnosticsTab() === "gates"} onPress={() => diagnosticsTab.set("gates")}>
                <Text class="text-[11.5px] text-foreground">{t("verify.gateHistory")}</Text>
              </Btn>
            </View>

            <SwitchView identity={diagnosticsTab()} class="flex-col" testID="mission-diagnostics-content">
            <If when={diagnosticsTab() === "events"}>
              <View class="flex-col gap-1.5">
                <Each of={s.missionEvents().slice(-50)} key={(e) => String(e.seq)}>
                  {(e) => (
                    <View class="border-b border-border pb-1.5">
                      <Text class="font-mono text-[10.5px] text-foreground">#{e().seq} {e().type}</Text>
                      <Text class="text-[10px] text-faint">{e().actor} · {relativeTime(e().ts)}</Text>
                    </View>
                  )}
                </Each>
              </View>
            </If>
            <If when={diagnosticsTab() === "gates"}>
              <View class="flex-col gap-1.5">
                <Each of={m().gates} key={(g) => g.id}>
                  {(g) => (
                    <View class="flex-row items-center gap-2 py-1">
                      <Text class="text-[11.5px] text-foreground flex-1">{gateNameLabel(g().name)}</Text>
                      <Chip label={statusLabel(g().status)} />
                    </View>
                  )}
                </Each>
              </View>
            </If>

            </SwitchView>

            <Text class="text-[10.5px] text-faint" style={{ lineHeight: 16 }}>
              {t("mission.taskMetaSummary", { id: m().id, version: m().planVersion || 0, pipeline: pipelineLabel(m().pipeline), mode: confirmModeLabel(confirmModeOf(m(), s.missionConfirmMode())) })}
            </Text>
          </View>
        </Scroll>
      </EntryView>
    </If>
  );
}

function stepsToBlocks(steps: ReturnType<typeof traceToSteps>) {
  return steps
    .filter((s) => s.kind === "text" || s.kind === "tools")
    .map((s) =>
      s.kind === "text" ? { kind: "text" as const, text: s.text } : { kind: "tools" as const, tools: s.kind === "tools" ? s.tools : [] }
    );
}

function blackboardSummary(v: unknown): string {
  if (!v) return "";
  if (typeof v === "string") return v.slice(0, 160);
  if (typeof v === "object") {
    const o = v as Record<string, unknown>;
    if (typeof o.message === "string") return o.message.slice(0, 160);
  }
  try {
    return JSON.stringify(v).slice(0, 140);
  } catch {
    return String(v);
  }
}

function gateFailureText(result: unknown): string {
  if (!result || typeof result !== "object") return "";
  const r = result as Record<string, unknown>;
  if (Array.isArray(r.errors) && r.errors.length > 0) {
    const first = r.errors[0] as Record<string, unknown>;
    return String(first.message || t("mission.planCheckFailed"));
  }
  return "";
}

function UserBubble(props: { text: string }) {
  return (
    <View class="flex-col items-end gap-1" style={{ minWidth: 0 }}>
      <Text class="text-[11px] text-faint pr-1">{t("common.you")}</Text>
      <View
        class="rounded-[14px] border border-border bg-surface px-3.5 py-2.5"
        style={{ maxWidth: "85%", minWidth: 0 }}
      >
        <MarkdownText text={() => props.text} />
      </View>
    </View>
  );
}


function TeamSegmentView(props: {
  seg: TeamSegment;
  m: () => MissionDetail;
  s: AppState;
  getExpanded: (k: string) => boolean | undefined;
  setExpanded: (k: string, v: boolean) => void;
}) {
  const seg = () => props.seg;
  return (
    <View class="flex-col" style={{ minWidth: 0 }}>
      <If when={seg().kind === "user"}>
        <UserBubble text={(seg() as Extract<TeamSegment, { kind: "user" }>).text} />
      </If>
      <If when={seg().kind === "planner"}>
        <PlannerBlock
          seg={(seg() as Extract<TeamSegment, { kind: "planner" }>)}
          m={props.m}
          s={props.s}
          getExpanded={props.getExpanded}
          setExpanded={props.setExpanded}
        />
      </If>
      <If when={seg().kind === "workers"}>
        <WorkerSegment
          seg={(seg() as Extract<TeamSegment, { kind: "workers" }>)}
          s={props.s}
          getExpanded={props.getExpanded}
          setExpanded={props.setExpanded}
        />
      </If>
    </View>
  );
}

function PlannerBlock(props: {
  seg: Extract<TeamSegment, { kind: "planner" }>;
  m: () => MissionDetail;
  s: AppState;
  getExpanded: (k: string) => boolean | undefined;
  setExpanded: (k: string, v: boolean) => void;
}) {
  const open = () => props.getExpanded(props.seg.key + ":open") === true;
  return (
    <Disclosure open={open()} class="flex-col rounded-[10px] border border-border bg-surface px-3.5 py-2.5 gap-2" content={

        <FlowBlocks
          scope={() => props.seg.key}
          blocks={() => stepsToBlocks(props.seg.steps)}
          running={() => props.seg.running}
          expanded={props.getExpanded}
          onExpandedChange={props.setExpanded}
        />
    }>
      <View
        class="flex-row items-center gap-2"
        role="button"
        accessibilityLabel={open() ? t("action.collapsePlanning") : t("action.expandPlanning")}
        onPress={() => props.setExpanded(props.seg.key + ":open", !open())}
      >
        <View class={props.seg.running ? "animate-spin motion-reduce:animate-none text-accent" : "text-muted-foreground"}>
          <Icon name={props.seg.running ? "loader-circle" : "list"} size={13} />
        </View>
        <Text class="text-[12px] text-foreground flex-1" style={{ fontWeight: 550 }}>
          {props.seg.running
            ? t("mission.plannerReadingHint")
            : activeTasks(props.m()).length > 0
            ? t("mission.tasksGenerated", { count: activeTasks(props.m()).length })
            : t("mission.planningProcess")}
        </Text>
        <SwitchView identity={props.seg.running} class="flex-row items-center gap-1">
          <Text class="text-[11px] text-muted-foreground">{open() ? t("action.hideDetails") : t("action.viewDetails")}</Text>
          <AnimatedIcon name={open() ? "chevron-up" : "chevron-down"} identity={open()} size={12} />
        </SwitchView>
      </View>

    </Disclosure>
  );
}

function WorkerSegment(props: {
  seg: Extract<TeamSegment, { kind: "workers" }>;
  s: AppState;
  getExpanded: (k: string) => boolean | undefined;
  setExpanded: (k: string, v: boolean) => void;
}) {
  return (
    <WorkerPanel
      title={() => props.seg.title}
      sub={() => props.seg.sub}
      entries={() => props.seg.entries}
      trace={() => props.s.missionTrace()}
      toolsFor={(id) => props.s.missionAttemptTools()[id]}
      onLoadTools={(id) => void props.s.loadMissionAttemptTools(id)}
      expanded={props.getExpanded}
      onExpandedChange={props.setExpanded}
      expandedShared={(key) => props.s.expandedTools()[key]}
      onExpandedShared={(k, v) => props.s.setExpandedTool(k, v)}
      onSteer={(id, msg) => void props.s.steerAttempt(id, msg)}
      onTakeover={(id) => void props.s.takeoverAttempt(id)}
      onHandback={(id, sum) => void props.s.handbackAttempt(id, sum)}
    />
  );
}
