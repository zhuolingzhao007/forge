import { computed, Image, signal, Text, View } from "nsh";
import { Textarea } from "../../ui/input";
import { Icon } from "ui-native";
import appIcon from "../../assets/app-icon.png";
import type { AppState } from "../../store";
import { liveBlocks } from "../../lib/turns";
import type {
  ChatTurn as ChatTurnModel,
  RunPlan,
  VerificationItem,
} from "../../types";
import { AttachmentChip } from "../../ui/attachments";
import { ActivityDots } from "../../ui/activity";
import { DiffCard, VerificationCard } from "../../ui/cards";
import { CopyButton } from "../../ui/copy";
import { Btn, Chip } from "../../ui/primitives";
import { PlanCard } from "./PlanCard";
import { FlowBlocks } from "../timeline/FlowBlocks";
import { AnimatedIcon, EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN, FADE_IN } from "../../ui/motion";
import { chatMotionPhase } from "../../ui/motionEntry";

/** One user/agent turn in the conversation thread. */
export function ChatTurn(props: { s: AppState; turn: () => ChatTurnModel; animateEntry?: boolean }) {
  const s = props.s;
  const t = () => props.turn();
  const isLive = () => t().live;
  const activeAtMount = !!t().live;
  const freshTurn = !!props.animateEntry;
  const prompt = () => t().prompt;
  const blocks = computed(() => (isLive() && s.live() ? liveBlocks(s.live()!) : t().blocks));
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
  const phase = computed(() => {
    const live = isLive() ? s.live() : null;
    const pending = !!(live?.pendingApproval || live?.pendingQuestion || live?.pendingPlan);
    const current = blocks();
    return chatMotionPhase(running(), pending, !!error(), t().status, current[current.length - 1]?.kind);
  });
  const phaseLabel = () => ({ waiting: "准备执行", thinking: "分析中", tools: "使用工具", answer: "正在回答", approval: "等待确认", completed: "已完成", failed: "执行失败", cancelled: "已停止", paused: "已暂停", interrupted: "已中断", ended: "已结束" }[phase()]);
  const phaseIcon = () => ({ waiting: "circle-dashed", thinking: "brain", tools: "wrench", answer: "message-square", approval: "shield-check", completed: "circle-check", failed: "circle-alert", cancelled: "square", paused: "pause", interrupted: "circle-dashed", ended: "circle" }[phase()]);
  const statusText = () => {
    const live = s.live();
    if (isLive() && live && (live.pendingApproval !== null || !!live.pendingQuestion || !!live.pendingPlan)) {
      return "等待你的确认";
    }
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
      <EntryView enabled={freshTurn} preset={CARD_IN} class="flex-row gap-[10px]" testID={"user-message-" + t().id}>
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
                <Textarea
                  value={editText()}
                  onChange={(e) => editText.set(e.value)}
                  accessibilityLabel="编辑消息"
                  testID="edit-prompt-input"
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
      </EntryView>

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
            <SwitchView identity={phase()} preset={DETAIL_IN} class="flex-row items-center gap-1 text-muted-foreground" testID={"chat-phase-" + t().id}>
              <AnimatedIcon name={phaseIcon()} identity={phase()} size={11} />
              <Text class="text-[10.5px] text-muted-foreground">{phaseLabel()}</Text>
            </SwitchView>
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
            <EntryView enabled={activeAtMount} preset={FADE_IN} class="flex-col gap-1.5 rounded-[10px] border border-danger bg-danger-weak px-3 py-2.5 my-1.5">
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
            </EntryView>
          </If>

          <If when={blocks().length === 0 && running()}>
            <EntryView enabled={freshTurn} preset={FADE_IN} class="flex-row items-center gap-1.5">
              <Text class="text-[13px] text-muted-foreground" style={{ lineHeight: 21.5 }}>{statusText()}</Text>
              <ActivityDots />
            </EntryView>
          </If>

          <If when={!isLive() || s.live() !== null}>
            <FlowBlocks
              scope={() => t().id}
              blocks={blocks}
              running={running}
              expanded={expanded}
              onExpandedChange={setExpanded}
              animateInitial={freshTurn}
            />
          </If>

          <If when={t().plan !== null}>
            <EntryView enabled={activeAtMount} preset={CARD_IN}>
            <PlanCard
              plan={() => t().plan as RunPlan}
              onRunTeam={() => s.createMissionFromPlan((t().plan as RunPlan)?.plan?.objective || t().prompt || "")}
            />
            </EntryView>
          </If>

          <If when={!running() && !error() && (t().changes.length > 0 || t().verification !== null)}>
            <EntryView enabled={activeAtMount} preset={FADE_IN} class="flex-row items-center gap-2 pt-1 mt-1">
              <View class="text-success">
                <Icon name="circle-check" size={14} />
              </View>
              <Text class="text-[13px] text-foreground" style={{ fontWeight: 650 }}>交付成果</Text>
              <SwitchView identity={t().changes.length} class="flex-1">
              <Text class="text-[11.5px] text-muted-foreground">
                {t().changes.length > 0 ? `${t().changes.length} 个文件已修改` : "已完成"}
              </Text>
              </SwitchView>
            </EntryView>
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

        </View>
      </View>
    </View>
  );
}
