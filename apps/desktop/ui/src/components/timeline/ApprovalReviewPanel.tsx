import { effect, Scroll, Text, View, signal } from "nsh";
import { Input } from "../../ui/input";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { MissionDetail, PendingApproval, PendingPlan, PendingQuestion } from "../../types";
import {
  chatPlanApprovalItems,
  chatQuestionApprovalItems,
  chatToolApprovalItems,
  missionApprovalItems,
  type ReviewItem,
} from "../../lib/approvalReview";
import { Btn } from "../../ui/primitives";
import { Disclosure } from "../../ui/Disclosure";
import { AnimatedIcon, SwitchView } from "../../ui/MotionView";
import { DETAIL_IN } from "../../ui/motion";

/**
 * Bottom bar overlay covering the Composer.
 * Left: compact list of items to approve (no split pane inside).
 * Clicking an item opens its full detail in the main view's right side panel (like Task / Project Directory).
 * Footer: feedback input + approve / reject actions stay visible at all times.
 */
export function ApprovalReviewPanel(props: {
  s: AppState;
  mission?: () => MissionDetail;
  chatPlan?: () => PendingPlan | null;
  chatApproval?: () => PendingApproval | null;
  chatQuestion?: () => PendingQuestion | null;
  onClose: () => void;
  onSetConfirmMode: (mode: "auto" | "key" | "strict") => void;
}) {
  const feedback = signal("");
  const answerDraft = signal("");
  const selectedKey = signal("");
  const submitting = signal<Record<string, boolean>>({});
  const failure = signal("");

  const items = (): ReviewItem[] => {
    if (props.mission) return missionApprovalItems(props.mission());
    if (props.chatPlan && props.chatPlan()) return chatPlanApprovalItems(props.chatPlan()!);
    if (props.chatApproval && props.chatApproval()) return chatToolApprovalItems(props.chatApproval()!);
    if (props.chatQuestion && props.chatQuestion()) return chatQuestionApprovalItems(props.chatQuestion()!);
    return [];
  };

  const activeItem = (): ReviewItem | undefined => {
    const list = items();
    if (list.length === 0) return undefined;
    return list.find((i) => i.key === selectedKey()) || list[0];
  };

  const syncDetail = (item?: ReviewItem) => {
    if (item) {
      props.s.approvalDetailItem.set(item);
      props.s.approvalDetailOpen.set(true);
      if (props.s.nav() === "chat") {
        props.s.syncChatApprovalSidePanel(null, true);
      }
      if (props.s.nav() === "team") {
        props.s.rightPanelClosed.update((m) => ({ ...m, team: false }));
      }
    }
  };

  const selectItem = (item: ReviewItem) => {
    selectedKey.set(item.key);
    syncDetail(item);
  };

  const isChat = () => !props.mission;
  const failureActions = () => activeItem()?.actions;
  const isChatQuestion = () => activeItem()?.kind === "chat_question";

  const hasOpenPlanInbox = () => {
    const m = props.mission ? props.mission() : null;
    if (!m) return false;
    return m.inbox.some((i) => i.status === "open" && i.kind === "approval" && (i.payload as Record<string, unknown>)?.name === "plan_approval");
  };
  const planInboxId = () => {
    const m = props.mission ? props.mission() : null;
    const pi = m?.inbox.find((i) => i.status === "open" && i.kind === "approval" && (i.payload as Record<string, unknown>)?.name === "plan_approval");
    return pi?.id || "";
  };
  effect(() => {
    const list = items();
    if (!list.some((item) => item.key === selectedKey())) selectedKey.set(list[0]?.key || "");
  });
  const interactionKey = () => {
    if (!props.mission) return (props.s.currentRun() || "chat") + ":" + (props.chatPlan?.()?.id || props.chatApproval?.()?.id || props.chatQuestion?.()?.id || "");
    const item = activeItem();
    const id = item?.isPlanApproval ? planInboxId() : item?.inboxId || item?.proposalId || item?.key || "";
    return props.mission().id + ":" + id;
  };
  const busy = () => !!submitting()[interactionKey()];
  let previousInteraction = interactionKey();
  effect(() => {
    const key = interactionKey();
    if (key === previousInteraction) return;
    previousInteraction = key;
    feedback.set("");
    answerDraft.set("");
    failure.set("");
  });
  const submit = async (action: () => Promise<unknown>) => {
    if (busy()) return;
    const key = interactionKey();
    const previousNotice = props.s.notice();
    submitting.update((current) => ({ ...current, [key]: true }));
    failure.set("");
    try {
      await action();
      if (key === interactionKey()) failure.set(props.s.notice() !== previousNotice ? props.s.notice() : "提交未完成，请稍后重试");
    } catch (error) {
      if (key === interactionKey()) failure.set(String(error));
    } finally {
      submitting.update((current) => {
        const next = { ...current };
        delete next[key];
        return next;
      });
    }
  };

  const planTaskCount = () => items().filter((i) => i.isPlanApproval).length;

  const headerTitle = () => {
    if (isChat()) {
      if (props.chatPlan && props.chatPlan()) return "计划待审批";
      if (props.chatApproval && props.chatApproval()) return "操作待审批";
      return "AI 在等你回答";
    }
    if (hasOpenPlanInbox()) return `计划待确认 · ${planTaskCount()} 个任务`;
    return `需要你处理 · ${items().length} 项`;
  };

  const numLabel = (it: ReviewItem) => {
    const k = it.key;
    if (k.startsWith("task:")) return k.slice(5);
    if (k.startsWith("cptask:")) return String(items().findIndex((x) => x.key === k) + 1);
    return "•";
  };

  // Keep right panel synced to first item automatically if it is already open on approval.
  return (
    <View
      class="flex-col rounded-[14px] border border-primary bg-surface overflow-hidden"
      style={{
        boxShadow: "0 18px 48px rgba(16,24,40,0.22), 0 4px 12px rgba(16,24,40,0.10)",
      }}
      testID="approval-review-panel"
    >
      {/* Header */}
      <View class="flex-row items-center gap-2 px-4 py-2.5 border-b border-border bg-accent-weak" style={{ flexShrink: 0 }}>
        <View class="text-accent">
          <Icon name="list" size={14} />
        </View>
        <SwitchView identity={interactionKey()} preset={DETAIL_IN}>
          <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 650 }}>{headerTitle()}</Text>
        </SwitchView>
        <Text class="text-[11px] text-muted-foreground flex-1">
          点击条目，右侧查看完整详情后再决定
        </Text>
        <Btn variant="pill" onPress={() => { props.s.approvalSideDismissed.set(false); syncDetail(activeItem()); }} testID="approval-open-side-detail" style={{ height: 26 }}>
          <Text class="text-[11px] text-accent">在右侧查看详情</Text>
        </Btn>
        <Btn variant="pill" onPress={props.onClose} accessibilityLabel="收起审批面板" testID="approval-panel-collapse" style={{ height: 26 }}>
          <Text class="text-[11px] text-foreground">暂时收起</Text>
        </Btn>
      </View>

      {/* Compact clickable list */}
      <View class="flex-col px-2 py-1.5" style={{ maxHeight: 196, flexShrink: 0 }}>
        <Scroll class="flex-col" style={{ maxHeight: 184 }}>
          <View class="flex-col gap-0.5">
            <Each of={items()} key={(i) => i.key}>
              {(it) => {
                const item = () => it();
                const isSelected = () => (activeItem()?.key === item().key);
                return (
                  <View
                    class={
                      "flex-row items-center gap-2.5 rounded-[8px] px-2.5 py-[7px] transition duration-150 " +
                      (isSelected() ? "bg-accent-weak border border-primary" : "border border-transparent hover:bg-surface-2")
                    }
                    role="button"
                    accessibilityLabel={"查看详情 " + item().shortTitle}
                    testID={"approval-select-" + item().key.replace(/[^A-Za-z0-9_-]/g, "-")}
                    onPress={() => selectItem(item())}
                  >
                    <Text class="font-mono text-[10.5px] text-muted-foreground" style={{ width: 22, flexShrink: 0 }}>
                      {numLabel(item())}
                    </Text>
                    <Text class="text-[12px] text-foreground flex-1 truncate" style={{ minWidth: 0 }}>
                      {item().shortTitle}
                    </Text>
                    <Text class="font-mono text-[11px] text-accent truncate" style={{ maxWidth: 180, flexShrink: 0 }}>
                      {item().shortSub}
                    </Text>
                    <View class={isSelected() ? "text-accent" : "text-faint"} style={{ flexShrink: 0 }}>
                      <AnimatedIcon name={isSelected() ? "circle-check" : "chevron-right"} identity={isSelected()} size={12} />
                    </View>
                  </View>
                );
              }}
            </Each>
          </View>
        </Scroll>
      </View>

      {/* Action footer: input on its own full-width row, buttons below it (never side-by-side overlapping) */}
      <View class="flex-col gap-2 px-3.5 py-2.5 border-t border-border bg-surface-2" style={{ flexShrink: 0 }}>
        <Disclosure open={busy() || failure() !== ""} content={
          <SwitchView identity={busy() ? "submitting" : failure() ? "failed" : "ready"} class="flex-row items-center gap-2" testID="approval-submit-status">
            <View class={busy() ? "animate-spin motion-reduce:animate-none text-accent" : "text-danger"}>
              <Icon name={busy() ? "loader-circle" : "circle-alert"} size={13} />
            </View>
            <Text class={busy() ? "text-[11.5px] text-accent" : "text-[11.5px] text-danger"}>{busy() ? "正在提交，请稍候…" : failure()}</Text>
          </SwitchView>
        } />
        <Input
          disabled={busy()}
          value={isChatQuestion() ? answerDraft() : feedback()}
          onChange={(e) => {
            if (isChatQuestion()) answerDraft.set(e.value);
            else feedback.set(e.value);
          }}
          placeholder={failureActions() ? "给重试的补充说明（可选）…" : isChatQuestion() ? "输入自定义回答…" : isChat() ? "修改意见或拒绝理由（可选）…" : "修改意见（打回计划时作为反馈重新规划）…"}
          accessibilityLabel="审批修改意见"
          class="rounded-[8px] border border-border-strong bg-surface px-3 text-[12.5px] text-foreground placeholder:text-faint"
          testID={isChatQuestion() ? "question-input" : "approval-panel-feedback"}
          style={{ width: "100%", height: 36 }}
        />

        <View class="flex-row items-center gap-2 flex-wrap">
          <If when={isChatQuestion()}>
            <Btn
              variant="primary"
              disabled={busy() || !answerDraft().trim()}
              onPress={() => {
                const q = props.chatQuestion && props.chatQuestion();
                if (q) {
                  void submit(() => props.s.answerQuestion(q.id, answerDraft().trim()));
                }
              }}
              testID="question-answer"
            >
              <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 600 }}>发送回答</Text>
            </Btn>
            <Each of={(props.chatQuestion && props.chatQuestion()?.options) || []} key={(opt) => opt}>
              {(opt) => {
                const idx = () => (props.chatQuestion && props.chatQuestion()?.options.indexOf(opt()) !== undefined ? props.chatQuestion()!.options.indexOf(opt()) : 0);
                return (
                  <Btn
                    variant="pill"
                    disabled={busy()}
                    testID={"question-option-" + String.fromCharCode(65 + idx())}
                    onPress={() => {
                      const q = props.chatQuestion && props.chatQuestion();
                      if (q) void submit(() => props.s.answerQuestion(q.id, opt()));
                    }}
                    style={{ height: 28 }}
                  >
                    <Text class="text-[12px] text-foreground">{opt()}</Text>
                  </Btn>
                );
              }}
            </Each>
          </If>

          <If when={isChat() && !isChatQuestion()}>
            <Btn variant="primary" disabled={busy()} onPress={decideChatApprove} testID={props.chatApproval && props.chatApproval() ? "approve-allow" : "plan-approve"}>
              <Icon name="check" size={12} />
              <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 600 }}>批准并执行</Text>
            </Btn>
            <Btn disabled={busy()} onPress={decideChatReject} testID={props.chatApproval && props.chatApproval() ? "approve-deny" : "plan-reject"}>
              <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>拒绝{feedback().trim() ? "并反馈" : ""}</Text>
            </Btn>
          </If>

          <If when={!!failureActions()}>
            <Btn variant="primary" disabled={busy()} onPress={() => answerFailure("retry")} testID="inbox-retry">
              <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 600 }}>重试</Text>
            </Btn>
            <If when={failureActions()?.includes("skip") === true}>
              <Btn disabled={busy()} onPress={() => answerFailure("skip")} testID="inbox-skip">
                <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>跳过此任务</Text>
              </Btn>
            </If>
            <Btn disabled={busy()} onPress={() => void submit(() => props.s.cancelMission())} testID="inbox-stop">
              <Text class="text-[12px] text-danger" style={{ fontWeight: 550 }}>停止团队任务</Text>
            </Btn>
          </If>

          <If when={!isChat() && !failureActions()}>
            <If when={hasOpenPlanInbox()}>
              <Btn variant="primary" disabled={busy()} onPress={() => {
                const id = planInboxId();
                if (id) void submit(() => props.s.answerInbox(id, "pass"));
              }} testID="mission-plan-approve">
                <Icon name="check" size={12} />
                <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 600 }}>批准并开始执行</Text>
              </Btn>
            </If>
            <If when={activeItem() && !activeItem()!.isPlanApproval && activeItem()!.inboxId}>
              <Btn variant="primary" disabled={busy()} onPress={() => {
                const id = activeItem()!.inboxId;
                if (id) {
                  void submit(() => props.s.answerInbox(id, "pass"));
                }
              }} testID={"inbox-pass-" + activeItem()!.inboxId}>
                <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 600 }}>批准此项</Text>
              </Btn>
            </If>
            <Btn disabled={busy()} onPress={rejectSelected} testID={!hasOpenPlanInbox() && activeItem()?.inboxId ? "inbox-fail-" + activeItem()!.inboxId : "mission-plan-reject"}>
              <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>
                {hasOpenPlanInbox() ? "打回调整计划" : "拒绝"}
              </Text>
            </Btn>
            <Btn variant="pill" onPress={() => props.onSetConfirmMode("auto")} testID="mission-plan-auto">
              <Text class="text-[11.5px] text-muted-foreground">切为全自动</Text>
            </Btn>
          </If>
        </View>
      </View>
    </View>
  );

  function decideChatApprove() {
    if (props.chatPlan && props.chatPlan()) {
      const id = props.chatPlan()!.id;
      void submit(() => props.s.decidePlan(id, true, ""));
    } else if (props.chatApproval && props.chatApproval()) {
      const id = props.chatApproval()!.id;
      void submit(() => props.s.approve(id, true, false));
    }
  }

  function decideChatReject() {
    const fb = feedback().trim();
    if (props.chatPlan && props.chatPlan()) {
      const id = props.chatPlan()!.id;
      void submit(() => props.s.decidePlan(id, false, fb));
    } else if (props.chatApproval && props.chatApproval()) {
      const id = props.chatApproval()!.id;
      void submit(() => props.s.approve(id, false, false));
    }
  }

  function answerFailure(decision: "retry" | "skip") {
    const id = activeItem()?.inboxId;
    if (id) void submit(() => props.s.answerInbox(id, decision, feedback().trim() || undefined));
  }

  function rejectSelected() {
    const fb = feedback().trim();
    if (hasOpenPlanInbox()) {
      const id = planInboxId();
      if (id) void submit(() => props.s.answerInbox(id, "fail", fb || undefined));
      return;
    }
    const it = activeItem();
    if (it?.proposalId) {
      void submit(() => props.s.answerPlanChange(it.proposalId!, false, fb));
    } else if (it?.inboxId) {
      void submit(() => props.s.answerInbox(it.inboxId!, "fail", fb || undefined));
    }
  }
}
