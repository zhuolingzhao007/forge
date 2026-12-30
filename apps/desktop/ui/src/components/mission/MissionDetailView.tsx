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
  type ConfirmMode,
  type TeamSegment,
} from "../../lib/timeline";
import { gateNameLabel, pipelineLabel, relativeTime, stageKindLabel, statusLabel } from "../../ui/format";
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

export function MissionDetailView(props: { s: AppState; mission: MissionDetail; onCloseDiagnostics?: () => void; diagnosticsOpen?: boolean }) {
  const s = props.s;
  const m = () => props.mission;
  const status = () => m().status;
  const messageDraft = signal("");
  const messageInputRef = signal<InputRef | undefined>(undefined);
  const approvalCollapsed = signal(false);
  const expanded = signal<Record<string, boolean>>({});
  const drawerOpen = () => props.diagnosticsOpen === true;
  const diagnosticsTab = signal<"events" | "gates">("events");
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

  const getExpanded = (key: string) => expanded()[key];
  const setExpanded = (key: string, value: boolean) => expanded.update((map) => ({ ...map, [key]: value }));

  const sendMessage = () => {
    const text = messageDraft().trim();
    if (!text) return;
    autoScroll.set(true);
    messageDraft.set("");
    void s.sendMissionMessage(text);
  };

  const answerInbox = (inboxId: string, pass: boolean, feedback?: string) =>
    void s.answerInbox(inboxId, pass ? "pass" : "fail", feedback);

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

  const composerPlaceholder = () => {
    if (status() === "running") {
      if (m().stages.some((st) => st.kind === "plan" && st.status === "gating")) {
        return "修改计划直接输入意见发送；输入「批准」或点上方按钮开始执行…";
      }
      return "补充要求会立即发给正在执行的成员…（Enter 发送）";
    }
    if (status() === "completed" || status() === "failed" || status() === "cancelled") {
      return "基于已有成果继续提新要求（只增量修改，不重做已完成的任务）…";
    }
    if (status() === "paused") return "输入调整要求发送，或点上方「继续」恢复执行…";
    return "描述团队目标，自动拆分并行任务…";
  };

  const hasPendingApprovals = () => {
    if (status() !== "running") return false;
    return m().inbox.some((i) => {
      if (i.status !== "open") return false;
      const p = (i.payload || {}) as Record<string, unknown>;
      return i.kind === "tool_approval" || i.kind === "plan_change" || !!p.gateId || !!p.proposalId;
    });
  };
  const pendingCount = () => m().inbox.filter((i) => i.status === "open").length;

  const trackSegments = createEntryTracker(m().id, buildTeamSegments(m(), s.missionTrace(), s.missionAttemptTools()).map((segment) => segment.key), true);
  const segmentEntries = computed(() => {
    const list = buildTeamSegments(m(), s.missionTrace(), s.missionAttemptTools());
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
      return files.length > 0 ? `${files.length} 个文件已就绪。\n${lines.join("\n")}`.trim() : `所有任务已合并完成。`;
    }
    if (status() === "failed") {
      const lastEventReason = m().gates.find((g) => g.status === "failed" && g.result);
      const triage = (m().triage || []).slice(-1)[0];
      return triage?.action || m().pauseReason || (lastEventReason ? gateFailureText(lastEventReason.result) : "请查看执行记录中的失败原因，或直接补充要求继续。");
    }
    if (status() === "cancelled") return "任务已停止。已写入的文件保留在目录中，可在下方继续发指令接着做。";
    return m().pauseReason || "";
  };

  return (
    <View class="flex-col flex-1 bg-background" style={{ minHeight: 0, minWidth: 0, position: "relative" }}>
      {/* Top status strip — single compact row, never wrapping */}
      <View class="flex-row items-center gap-3 px-4 border-b border-border bg-surface" style={{ height: 38, flexShrink: 0 }}>
        <SwitchView identity={status()} testID="mission-status-motion">
        <StatusBadge
          label={statusLabel(status())}
          tone={status() === "completed" ? "success" : status() === "failed" ? "danger" : status() === "running" ? "brand" : "neutral"}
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
        <Text class="text-[11px] text-muted-foreground whitespace-nowrap" style={{ flexShrink: 0 }}>
          {status() === "completed" ? "用时 " + elapsedText() : elapsedText()}
          {spentTokens() > 0 ? " · " + formatTokens(spentTokens()) : ""}
          {spentCost() > 0 ? " · " + formatCostUsd(spentCost()) : ""}
        </Text>
        </SwitchView>
      </View>

      {/* Scrollable conversation stream */}
      <View class="flex-1 flex-col" style={{ minHeight: 0 }}>
        <Scroll ref={scrollRef} onScrollDragStart={() => autoScroll.set(false)} testID="mission-conversation-scroll" class="flex-1" style={{ minHeight: 0 }}>
          <View class="flex-col gap-5" style={{ width: "100%", maxWidth: 840, alignSelf: "center", paddingLeft: 20, paddingRight: 20, paddingTop: 20, paddingBottom: 24 }}>
            <If when={!!m().forkVariant && !!m().parentId}>
              <View class="flex-row items-center gap-2 flex-wrap">
                <Chip label={`分叉变体：${m().forkVariant}`} tone="accent" />
                <Btn variant="pill" onPress={() => void s.adoptFork(m().id)} testID="mission-adopt-fork">
                  <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>采纳回父任务</Text>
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
                title={() => (status() === "cancelled" ? "已取消" : "已暂停")}
                summary={outcomeSummary}
                files={() => []}
              />
              </EntryView>
            </If>

            <If when={status() === "failed"}>
              <EntryView enabled={newlyFinished()} preset={CARD_IN}>
              <OutcomeCard
                status="failed"
                title={() => "任务未能完成"}
                summary={outcomeSummary}
                files={() => []}
              />
              </EntryView>
            </If>

            <If when={status() === "completed"}>
              <EntryView enabled={newlyFinished()} preset={CARD_IN}>
              <OutcomeCard
                status="completed"
                title={() => "已完成交付"}
                summary={outcomeSummary}
                files={() => changedFilesOf(m().attempts, activeTasks(m()))}
                onOpenFile={(path) => void s.openFileReview(path)}
                extraAction={() => {}}
                extraActionLabel="继续提要求"
                testID="mission-outcome"
              />
              </EntryView>
            </If>
          </View>
        </Scroll>
      </View>

      {/* Bottom zone: Composer always mounted, approval overlay covers it at bottom */}
      <View class="relative" style={{ flexShrink: 0, overflow: "visible", zIndex: 20 }}>
        <Composer
          s={s}
          draft={messageDraft}
          inputRef={messageInputRef}
          placeholder={composerPlaceholder()}
          submitLabel="发送"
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

        <If when={hasPendingApprovals() && approvalCollapsed()}>
          <View class="absolute left-0 right-0 items-center" style={{ bottom: 16, pointerEvents: "box-none" }}>
            <View style={{ pointerEvents: "auto" }}>
              <Btn variant="primary" onPress={() => approvalCollapsed.set(false)} testID="mission-approval-reopen">
                <Icon name="shield-check" size={13} />
                <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 600 }}>
                  有 {pendingCount()} 项待你确认 · 点击展开审批
                </Text>
              </Btn>
            </View>
          </View>
        </If>

        <If when={hasPendingApprovals() && !approvalCollapsed()}>
          <View
            class="absolute left-0 right-0 bottom-0 items-center"
            style={{
              paddingLeft: 12,
              paddingRight: 12,
              paddingBottom: 8,
              zIndex: 30,
              pointerEvents: "auto",
            }}
          >
            <EntryView preset={CARD_IN} style={{ width: "100%", maxWidth: 880, minWidth: 0 }}>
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

      {/* Diagnostics / secondary actions drawer */}
      <If when={drawerOpen()}>
        <EntryView preset={PANEL_IN}
          class="flex-col bg-surface border-l border-border"
          style={{ position: "absolute", top: 0, bottom: 0, right: 0, width: 360, zIndex: 30 }}
        >
          <View class="flex-row items-center justify-between px-4 py-3 border-b border-border" style={{ flexShrink: 0 }}>
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>详情与诊断</Text>
            <Btn variant="icon-sm" onPress={() => props.onCloseDiagnostics && props.onCloseDiagnostics()} accessibilityLabel="关闭详情与诊断">
              <Icon name="x" size={14} />
            </Btn>
          </View>
          <Scroll class="flex-1" style={{ minHeight: 0 }}>
            <View class="flex-col gap-4 p-4">
              <View class="flex-col gap-2">
                <Text class="text-[11.5px] text-faint" style={{ fontWeight: 600 }}>常用操作</Text>
                <View class="flex-row flex-wrap gap-2">
                  <Btn variant="pill" onPress={() => void s.refreshActiveMission()} testID="mission-refresh">
                    <Text class="text-[11.5px] text-foreground">刷新</Text>
                  </Btn>
                  <Btn variant="pill" onPress={() => void s.forkMission()} testID="mission-fork">
                    <Text class="text-[11.5px] text-foreground">分叉对比</Text>
                  </Btn>
                  <Btn variant="pill" onPress={() => void s.askDeleteMission(m())} testID="mission-delete-drawer">
                    <Text class="text-[11.5px] text-danger">删除任务</Text>
                  </Btn>
                  <If when={status() === "completed" || status() === "failed" || status() === "cancelled"}>
                    <Btn variant="pill" onPress={() => void s.archiveMission()} testID="mission-archive">
                      <Text class="text-[11.5px] text-foreground">归档任务</Text>
                    </Btn>
                  </If>
                </View>
              </View>

              <View class="flex-col gap-2">
                <Text class="text-[11.5px] text-faint" style={{ fontWeight: 600 }}>阶段与回滚（仅当前轮次）</Text>
                <Each of={m().stages} key={(st) => st.id}>
                  {(st) => (
                    <View class="flex-row items-center gap-2 py-1">
                      <Text class="text-[12px] text-foreground flex-1">{stageKindLabel(st().kind)}</Text>
                      <Chip label={statusLabel(st().status)} />
                      <If when={st().status === "passed"}>
                        <Btn variant="pill" onPress={() => void s.rollbackMission(st().id)} testID={"mission-rollback-" + st().id} style={{ height: 26 }}>
                          <Text class="text-[11px] text-muted-foreground">回滚到此</Text>
                        </Btn>
                      </If>
                    </View>
                  )}
                </Each>
              </View>

              <If when={(m().blackboard || []).length > 0}>
                <View class="flex-col gap-1.5">
                  <Text class="text-[11.5px] text-faint" style={{ fontWeight: 600 }}>团队共享约定</Text>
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
                  <Text class="text-[11.5px] text-foreground">原始事件（{s.missionEvents().length}）</Text>
                </Btn>
                <Btn variant="pill" active={diagnosticsTab() === "gates"} onPress={() => diagnosticsTab.set("gates")}>
                  <Text class="text-[11.5px] text-foreground">历史门禁</Text>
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
                {`任务 ID：${m().id}\n计划 v${m().planVersion || 0} · 模板 ${pipelineLabel(m().pipeline)} · ${confirmModeLabel(confirmModeOf(m(), s.missionConfirmMode()))}`}
              </Text>
            </View>
          </Scroll>
        </EntryView>
      </If>
    </View>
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
    return String(first.message || "计划检查未通过");
  }
  return "";
}

function UserBubble(props: { text: string }) {
  return (
    <View class="flex-col items-end gap-1" style={{ minWidth: 0 }}>
      <Text class="text-[11px] text-faint pr-1">你</Text>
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
        accessibilityLabel={open() ? "收起规划过程" : "展开规划过程"}
        onPress={() => props.setExpanded(props.seg.key + ":open", !open())}
      >
        <View class={props.seg.running ? "animate-spin motion-reduce:animate-none text-accent" : "text-muted-foreground"}>
          <Icon name={props.seg.running ? "loader-circle" : "list"} size={13} />
        </View>
        <Text class="text-[12px] text-foreground flex-1" style={{ fontWeight: 550 }}>
          {props.seg.running
            ? "规划成员正在阅读项目并拆分任务…"
            : activeTasks(props.m()).length > 0
            ? `已生成 ${activeTasks(props.m()).length} 个任务`
            : "规划过程"}
        </Text>
        <SwitchView identity={props.seg.running} class="flex-row items-center gap-1">
          <Text class="text-[11px] text-muted-foreground">{open() ? "收起详情" : "查看详情"}</Text>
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
      onExpandedShared={(k, v) => props.s.expandedTools.update((map) => ({ ...map, [k]: v }))}
      onSteer={(id, msg) => void props.s.steerAttempt(id, msg)}
      onTakeover={(id) => void props.s.takeoverAttempt(id)}
      onHandback={(id, sum) => void props.s.handbackAttempt(id, sum)}
    />
  );
}
