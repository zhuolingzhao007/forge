import { Image, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import appIcon from "../../assets/app-icon.png";
import type { AppState } from "../../store";
import { liveBlocks } from "../../lib/turns";
import type {
  ChatTurn as ChatTurnModel,
  PendingApproval,
  PendingPlan,
  PendingQuestion,
  RunPlan,
  VerificationItem,
} from "../../types";
import { AttachmentChip } from "../../ui/attachments";
import { ActivityDots } from "../../ui/activity";
import { DiffCard, VerificationCard } from "../../ui/cards";
import { CopyButton } from "../../ui/copy";
import { Btn, Chip, inputClass } from "../../ui/primitives";
import { PlanApprovalCard } from "./PlanApprovalCard";
import { PlanCard } from "./PlanCard";
import { QuestionCard } from "./QuestionCard";
import { TurnBlockView } from "./TurnBlock";

function ApprovalCard(props: { pending: () => PendingApproval; onDecide: (id: string, allow: boolean, remember?: boolean) => void }) {
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-[9px]">
        <View class="text-warning">
          <Icon name="shield-check" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>需要审批</Text>
        <Chip label="等待确认" tone="warning" />
      </View>
      <View class="flex-col gap-2 px-3 py-2.5">
        <Text class="text-[12.5px] text-foreground">{props.pending().summary}</Text>
        <If when={props.pending().path !== ""}>
          <Text class="font-mono text-[11.5px] text-muted-foreground">{props.pending().path}</Text>
        </If>
        <View class="flex-row items-center gap-2 pt-1">
          <Btn variant="primary" onPress={() => props.onDecide(props.pending().id, true)} testID="approve-allow">
            <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>批准并运行</Text>
          </Btn>
          <Btn variant="pill" onPress={() => props.onDecide(props.pending().id, true, true)} testID="approve-remember">
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>总是允许</Text>
          </Btn>
          <Btn onPress={() => props.onDecide(props.pending().id, false)} testID="approve-deny">
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>拒绝</Text>
          </Btn>
        </View>
      </View>
    </View>
  );
}

/** One user/agent turn in the conversation thread. */
export function ChatTurn(props: { s: AppState; turn: () => ChatTurnModel }) {
  const s = props.s;
  const t = () => props.turn();
  const isLive = () => t().live;
  const prompt = () => t().prompt;
  const blocks = () => (isLive() && s.live() ? liveBlocks(s.live()!) : t().blocks);
  const text = () =>
    blocks()
      .filter((block) => block.kind === "text")
      .map((block) => (block as { kind: "text"; text: string }).text)
      .join("");
  const running = () => {
    if (isLive()) return s.live() ? s.live()!.running : t().running;
    return false;
  };
  const error = () => (isLive() && s.live() ? s.live()!.error : t().error);
  const pending = () => (isLive() && s.live() ? s.live()!.pendingApproval : t().pendingApproval);
  const pendingQuestion = () => (isLive() && s.live() ? s.live()!.pendingQuestion ?? null : null);
  const pendingPlan = () => (isLive() && s.live() ? s.live()!.pendingPlan ?? null : null);
  const statusText = () => {
    if (pending() !== null || pendingQuestion() !== null || pendingPlan() !== null) return "等待你的确认";
    const live = s.live();
    const raw = (live && live.status) || "正在理解任务并检查项目";
    return raw.replace(/…+$/, "").replace(/\.\.\.$/, "").trim() || "正在处理";
  };
  const expanded = (key: string) => s.expandedTools()[key];
  const setExpanded = (key: string, value: boolean) => {
    s.expandedTools.update((m) => ({ ...m, [key]: value }));
  };
  const editing = signal(false);
  const editText = signal("");
  const startEdit = () => {
    editText.set(prompt());
    editing.set(true);
  };
  const saveEdit = async () => {
    const ok = await s.forkFromTurn(t().id, editText());
    if (ok) editing.set(false);
  };

  return (
    <View class="flex-col gap-4">
      <View class="flex-row gap-[10px]">
        <View
          class="items-center justify-center rounded-[7px] bg-border"
          style={{ width: 24, height: 24, flexShrink: 0, marginTop: 1 }}
        >
          <Text class="text-[11px] text-muted-foreground" style={{ fontWeight: 650 }}>你</Text>
        </View>
        <View class="flex-1 flex-col" style={{ minWidth: 0 }}>
          <View class="flex-row items-center gap-1.5 mb-[3px]">
            <Text class="text-[11.5px] text-muted-foreground">你</Text>
            <View style={{ flex: 1 }} />
            <If when={!t().live && !editing()}>
              <Btn variant="pill" onPress={startEdit} testID={"edit-user-" + t().id} style={{ height: 24 }}>
                <Text class="text-[11px] text-foreground">编辑</Text>
              </Btn>
              <Btn variant="pill" onPress={() => void s.forkFromTurn(t().id)} testID={"fork-user-" + t().id} style={{ height: 24 }}>
                <Text class="text-[11px] text-foreground">分叉</Text>
              </Btn>
            </If>
            <CopyButton text={prompt} testID={"copy-user-" + t().id} />
          </View>
          <View class="rounded-[10px] border border-border bg-surface px-3 py-[9px]">
            <If when={editing()}>
              <View class="flex-col gap-2">
                <Input
                  value={editText()}
                  onChange={(e) => editText.set(e.value)}
                  multiline
                  accessibilityLabel="编辑消息"
                  testID="edit-prompt-input"
                  class={inputClass}
                  style={{ minHeight: 70, maxHeight: 200, paddingVertical: 8 }}
                />
                <View class="flex-row items-center justify-end gap-2">
                  <Btn
                    variant="primary"
                    disabled={editText().trim() === ""}
                    onPress={() => void saveEdit()}
                    testID="edit-prompt-save"
                  >
                    <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>保存并重跑（新分支）</Text>
                  </Btn>
                  <Btn variant="pill" onPress={() => editing.set(false)} testID="edit-prompt-cancel">
                    <Text class="text-[12px] text-foreground">取消</Text>
                  </Btn>
                </View>
              </View>
            </If>
            <If when={!editing()}>
              <Text class="text-[13px] text-foreground" style={{ lineHeight: 19.5 }}>{prompt()}</Text>
              <If when={(t().attachments || []).length > 0}>
                <View class="flex-row flex-wrap gap-1.5 pt-2 mt-2 border-t border-border">
                  <Each of={t().attachments || []} key={(a, i) => a.name + ":" + i}>
                    {(att) => <AttachmentChip att={() => att()} />}
                  </Each>
                </View>
              </If>
            </If>
          </View>
        </View>
      </View>

      <View class="flex-row gap-[10px]">
        <Image
          src={appIcon}
          testID="assistant-avatar"
          accessibilityLabel="Forge"
          style={{ width: 24, height: 24, flexShrink: 0, marginTop: 1 }}
        />
        <View class="flex-1 flex-col" style={{ minWidth: 0 }}>
          <View class="flex-row items-center gap-1.5 mb-[3px]">
            <Text class="text-[11.5px] text-muted-foreground">Forge</Text>
            <Chip label="Agent" />
            <View style={{ flex: 1 }} />
            <If when={!t().live && !running() && prompt().trim() !== ""}>
              <Btn variant="pill" onPress={() => void s.forkFromTurn(t().id)} testID={"regenerate-" + t().id} style={{ height: 24 }}>
                <Text class="text-[11px] text-foreground">重新生成</Text>
              </Btn>
            </If>
            <If when={text() !== ""}>
              <CopyButton text={text} testID={"copy-assistant-" + t().id} />
            </If>
          </View>

          <If when={error() !== null}>
            <View class="flex-col gap-1.5 rounded-[10px] border border-danger bg-danger-weak px-3 py-2.5 my-1.5">
              <View class="flex-row items-center gap-1.5">
                <View class="text-danger">
                  <Icon name="circle-alert" size={14} />
                </View>
                <Text class="text-[12.5px] text-danger" style={{ fontWeight: 600 }}>执行失败</Text>
              </View>
              <Text class="text-[12px] text-danger">{error() || ""}</Text>
              <View class="flex-row items-center gap-2 pt-1">
                <Btn onPress={() => s.retry(prompt())}>
                  <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>重试</Text>
                </Btn>
                <Btn onPress={() => s.settingsOpen.set(true)}>
                  <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>打开设置</Text>
                </Btn>
              </View>
            </View>
          </If>

          <If when={blocks().length === 0 && running()}>
            <View class="flex-row items-center gap-1.5">
              <Text class="text-[13px] text-muted-foreground" style={{ lineHeight: 21.5 }}>{statusText()}</Text>
              <ActivityDots />
            </View>
          </If>

          <Each of={blocks()} key={(block, index) => t().id + ":block:" + index}>
            {(block, index) => (
              <TurnBlockView
                turnId={() => t().id}
                block={block}
                index={index}
                last={() => index() === blocks().length - 1}
                running={running}
                expanded={expanded}
                onExpandedChange={setExpanded}
              />
            )}
          </Each>

          <If when={t().plan !== null}>
            <PlanCard
              plan={() => t().plan as RunPlan}
              onRunTeam={() => s.usePlanForTeam(t().plan)}
            />
          </If>

          <If when={t().changes.length > 0}>
            <DiffCard
              turnId={() => t().id}
              changes={() => t().changes}
              expanded={expanded}
              onExpandedChange={setExpanded}
              onUndo={!t().live && t().runId ? () => void s.undoRun(t().runId as string) : undefined}
              onUndoFile={!t().live && t().runId ? (path) => void s.undoRun(t().runId as string, path) : undefined}
              hunkStateFor={!t().live && t().runId ? (path) => s.hunkStateFor(t().runId as string, path) : undefined}
              onLoadHunks={!t().live && t().runId ? (path) => void s.loadRunHunks(t().runId as string, path) : undefined}
              onRejectHunk={
                !t().live && t().runId
                  ? (path, hunkIndex) => s.revertRunHunk(t().runId as string, path, hunkIndex)
                  : undefined
              }
              steps={!t().live && t().runId ? () => s.runSteps()[t().runId as string] || [] : undefined}
              stepsLoading={!t().live && t().runId ? () => !!s.runStepsBusy()[t().runId as string] : undefined}
              onLoadSteps={!t().live && t().runId ? () => void s.loadRunSteps(t().runId as string) : undefined}
              onRollbackStep={
                !t().live && t().runId ? (step) => s.rollbackRunStep(t().runId as string, step) : undefined
              }
            />
          </If>

          <If when={t().verification !== null}>
            <VerificationCard item={() => t().verification as VerificationItem} />
          </If>

          <If when={pending() !== null}>
            <ApprovalCard
              pending={() => pending() as PendingApproval}
              onDecide={(id, allow, remember) => void s.approve(id, allow, remember)}
            />
          </If>

          <If when={pendingQuestion() !== null}>
            <QuestionCard
              question={() => pendingQuestion() as PendingQuestion}
              onAnswer={(answer) => void s.answerQuestion((pendingQuestion() as PendingQuestion).id, answer)}
            />
          </If>

          <If when={pendingPlan() !== null}>
            <PlanApprovalCard
              pending={() => pendingPlan() as PendingPlan}
              onDecide={(id, approved, feedback) => void s.decidePlan(id, approved, feedback)}
            />
          </If>
        </View>
      </View>
    </View>
  );
}
