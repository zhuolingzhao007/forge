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
import { VerifyActions } from "./VerifyActions";
import { MissionStatus, MissionTimeline } from "../mission/MissionDetailView";
import { FlowBlocks } from "../timeline/FlowBlocks";
import { AnimatedIcon, EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN, FADE_IN } from "../../ui/motion";
import { chatMotionPhase } from "../../ui/motionEntry";
import { t } from "../../i18n";
import { allowsTeamExecution, normalizeScope } from "../../lib/scope";

/** One user/agent turn in the conversation thread. */
export function ChatTurn(props: { s: AppState; turn: () => ChatTurnModel; animateEntry?: boolean }) {
  const s = props.s;
  const turn = () => props.turn();
  const isLive = () => turn().live;
  const missionId = () => (isLive() ? s.live()?.missionId : null) || turn().missionId;
  const hasTeam = () => !!missionId() && s.missionDetail()?.id === missionId() && s.missionDetail()?.runId === turn().runId;
  const collapsed = signal(false);
  const toggleTeam = () => {
    if (hasTeam()) {
      collapsed.update((v) => !v);
    } else if (turn().runId && missionId()) {
      collapsed.set(false);
      void s.openDelegation(missionId()!, turn().runId!);
    }
  };
  const activeAtMount = !!turn().live;
  const freshTurn = !!props.animateEntry;
  const prompt = () => turn().prompt;
  const blocks = computed(() => (isLive() && s.live() ? liveBlocks(s.live()!) : turn().blocks));
  const text = () =>
    blocks()
      .filter((block) => block.kind === "text")
      .map((block) => (block as { kind: "text"; text: string }).text)
      .join("");
  const running = () => {
    if (isLive()) return s.live() ? s.live()!.running : turn().running;
    return false;
  };
  const error = () => (isLive() && s.live() ? s.live()!.error : turn().error);
  const phase = computed(() => {
    const live = isLive() ? s.live() : null;
    const pending = !!(live?.pendingApproval || live?.pendingQuestion || live?.pendingPlan);
    const current = blocks();
    return chatMotionPhase(running(), pending, !!error(), turn().status, current[current.length - 1]?.kind);
  });
  const phaseLabel = () => ({ waiting: t("status.preparingRun"), thinking: t("status.analyzingLabel"), tools: t("status.usingTools"), answer: t("status.responding"), approval: t("status.awaitingConfirmationLabel"), completed: t("status.completed"), failed: t("status.executionFailed"), cancelled: t("status.stopped"), paused: t("status.paused"), interrupted: t("status.interrupted"), ended: t("status.ended") }[phase()]);
  const phaseIcon = () => ({ waiting: "circle-dashed", thinking: "brain", tools: "wrench", answer: "message-square", approval: "shield-check", completed: "circle-check", failed: "circle-alert", cancelled: "square", paused: "pause", interrupted: "circle-dashed", ended: "circle" }[phase()]);
  const statusText = () => {
    const live = s.live();
    if (isLive() && live && (live.pendingApproval !== null || !!live.pendingQuestion || !!live.pendingPlan)) {
      return t("status.waitingConfirmation");
    }
    const raw = (live && live.status) || t("mission.understandingInspecting");
    return raw.replace(/…+$/, "").replace(/\.\.\.$/, "").trim() || t("status.processingLabel");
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
    const ok = await s.forkFromTurn(turn().id, editText());
    if (ok) editing.set(false);
  };

  return (
    <View class="flex-col gap-4">
      <EntryView enabled={freshTurn} preset={CARD_IN} class="flex-row gap-[10px]" testID={"user-message-" + turn().id}>
        <View
          class="items-center justify-center rounded-[7px] bg-border"
          style={{ width: 24, height: 24, flexShrink: 0, marginTop: 1 }}
        >
          <Text class="text-[11px] text-muted-foreground" style={{ fontWeight: 650 }}>{t("common.you")}</Text>
        </View>
        <View class="flex-1 flex-col" style={{ minWidth: 0 }}>
          <View class="flex-row items-center gap-1.5 mb-[3px]">
            <Text class="text-[11.5px] text-muted-foreground">{t("common.you")}</Text>
            <View style={{ flex: 1 }} />
            <If when={!turn().live && !editing()}>
              <Btn variant="pill" size="xs" onPress={startEdit} testID={"edit-user-" + turn().id}>
                <Text class="text-[11px] text-foreground">{t("action.editTitle")}</Text>
              </Btn>
              <Btn variant="pill" size="xs" onPress={() => void s.forkFromTurn(turn().id)} testID={"fork-user-" + turn().id}>
                <Text class="text-[11px] text-foreground">{t("action.fork")}</Text>
              </Btn>
            </If>
            <CopyButton text={prompt} testID={"copy-user-" + turn().id} />
          </View>
          <View class="rounded-[10px] border border-border bg-surface px-3 py-[9px]">
            <If when={editing()}>
              <View class="flex-col gap-2">
                <Textarea
                  value={editText()}
                  onChange={(e) => editText.set(e.value)}
                  accessibilityLabel={t("action.editMessage")}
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
                    <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("action.saveAndRerunBranch")}</Text>
                  </Btn>
                  <Btn variant="pill" onPress={() => editing.set(false)} testID="edit-prompt-cancel">
                    <Text class="text-[12px] text-foreground">{t("action.cancel")}</Text>
                  </Btn>
                </View>
              </View>
            </If>
            <If when={!editing()}>
              <Text class="text-[13px] text-foreground" style={{ lineHeight: 19.5 }}>{prompt()}</Text>
              <If when={(turn().attachments || []).length > 0}>
                <View class="flex-row flex-wrap gap-1.5 pt-2 mt-2 border-t border-border">
                  <Each of={turn().attachments || []} key={(a, i) => a.name + ":" + i}>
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
            <SwitchView identity={phase()} preset={DETAIL_IN} class="flex-row items-center gap-1 text-muted-foreground" testID={"chat-phase-" + turn().id}>
              <AnimatedIcon name={phaseIcon()} identity={phase()} size={11} />
              <Text class="text-[10.5px] text-muted-foreground">{phaseLabel()}</Text>
            </SwitchView>
            <View style={{ flex: 1 }} />
            <If when={!turn().live && !running() && prompt().trim() !== ""}>
              <Btn variant="pill" size="xs" onPress={() => void s.forkFromTurn(turn().id)} testID={"regenerate-" + turn().id}>
                <Text class="text-[11px] text-foreground">{t("action.regenerate")}</Text>
              </Btn>
            </If>
            <If when={text() !== ""}>
              <CopyButton text={text} testID={"copy-assistant-" + turn().id} />
            </If>
          </View>

          <If when={error() !== null}>
            <EntryView enabled={activeAtMount} preset={FADE_IN} class="flex-col gap-1.5 rounded-[10px] border border-danger bg-danger-weak px-3 py-2.5 my-1.5">
              <View class="flex-row items-center gap-1.5">
                <View class="text-danger">
                  <Icon name="circle-alert" size={14} />
                </View>
                <Text class="text-[12.5px] text-danger" style={{ fontWeight: 600 }}>{t("status.executionFailed")}</Text>
              </View>
              <Text class="text-[12px] text-danger">{error() || ""}</Text>
              <View class="flex-row items-center gap-2 pt-1">
                <Btn onPress={() => s.retry(prompt())}>
                  <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{t("action.retry")}</Text>
                </Btn>
                <Btn onPress={() => s.settingsOpen.set(true)}>
                  <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{t("action.openSettings")}</Text>
                </Btn>
              </View>
            </EntryView>
          </If>

          <If when={!!missionId()}>
            <View class="flex-col gap-2 py-2" testID={"team-activity-" + turn().runId}>
              <Btn variant="pill" onPress={toggleTeam} testID={"toggle-team-" + turn().runId}
                disabled={!hasTeam() && (s.busy() || !!s.activeDelegation()) && turn().runId !== s.currentRun()}>
                <Icon name={hasTeam() && !collapsed() ? "chevron-up" : "chevron-down"} size={12} />
                <Text class="text-[12px] text-accent">{hasTeam() && !collapsed() ? t("chat.hideTeamActivity") : t("chat.showTeamActivity")}</Text>
              </Btn>
              <If when={hasTeam()}>
                <MissionStatus s={s} mission={s.missionDetail()!} />
                <If when={!collapsed()}><MissionTimeline s={s} mission={s.missionDetail()!} /></If>
              </If>
            </View>
          </If>

          <If when={blocks().length === 0 && running() && !s.activeDelegation()}>
            <EntryView enabled={freshTurn} preset={FADE_IN} class="flex-row items-center gap-1.5">
              <Text class="text-[13px] text-muted-foreground" style={{ lineHeight: 21.5 }}>{statusText()}</Text>
              <ActivityDots />
            </EntryView>
          </If>

          <If when={!isLive() || s.live() !== null}>
            <FlowBlocks
              scope={() => turn().id}
              blocks={blocks}
              running={running}
              expanded={expanded}
              onExpandedChange={setExpanded}
              animateInitial={freshTurn}
            />
          </If>

          <If when={turn().plan !== null}>
            <EntryView enabled={activeAtMount} preset={CARD_IN}>
            <PlanCard
              plan={() => turn().plan as RunPlan}
              disabled={s.busy() || !!s.activeDelegation()}
              allowTeam={allowsTeamExecution(normalizeScope(s.settings().scope))}
              onRunTeam={() => void s.delegatePlan(turn())}
            />
            </EntryView>
          </If>

          <If when={!running() && !error() && (turn().changes.length > 0 || turn().verification !== null)}>
            <EntryView enabled={activeAtMount} preset={FADE_IN} class="flex-row items-center gap-2 pt-1 mt-1">
              <View class="text-success">
                <Icon name="circle-check" size={14} />
              </View>
              <Text class="text-[13px] text-foreground" style={{ fontWeight: 650 }}>{t("mission.deliverables")}</Text>
              <SwitchView identity={turn().changes.length} class="flex-1">
              <Text class="text-[11.5px] text-muted-foreground">
                {turn().changes.length > 0 ? t("git.filesModified", { count: turn().changes.length }) : t("status.completed")}
              </Text>
              </SwitchView>
            </EntryView>
          </If>

          <If when={turn().changes.length > 0}>
            <DiffCard
              turnId={() => turn().id}
              changes={() => turn().changes}
              expanded={expanded}
              onExpandedChange={setExpanded}
              onUndo={!turn().live && turn().runId ? () => void s.undoRun(turn().runId as string) : undefined}
              onUndoFile={!turn().live && turn().runId ? (path) => void s.undoRun(turn().runId as string, path) : undefined}
              hunkStateFor={!turn().live && turn().runId ? (path) => s.hunkStateFor(turn().runId as string, path) : undefined}
              onLoadHunks={!turn().live && turn().runId ? (path) => void s.loadRunHunks(turn().runId as string, path) : undefined}
              onRejectHunk={
                !turn().live && turn().runId
                  ? (path, hunkIndex) => s.revertRunHunk(turn().runId as string, path, hunkIndex)
                  : undefined
              }
              steps={!turn().live && turn().runId ? () => s.runSteps()[turn().runId as string] || [] : undefined}
              stepsLoading={!turn().live && turn().runId ? () => !!s.runStepsBusy()[turn().runId as string] : undefined}
              onLoadSteps={!turn().live && turn().runId ? () => void s.loadRunSteps(turn().runId as string) : undefined}
              onRollbackStep={
                !turn().live && turn().runId ? (step) => s.rollbackRunStep(turn().runId as string, step) : undefined
              }
            />
          </If>

          <If when={turn().verification !== null}>
            <VerificationCard
              item={() => turn().verification as VerificationItem}
              actions={
                !turn().live && !missionId() ? (
                  <VerifyActions
                    busy={() => s.verifyBusy() && s.verifyTurnId() === turn().id}
                    disabled={() => s.verifyBusy() && s.verifyTurnId() !== turn().id}
                    onRun={(level) => void s.runTurnVerify(turn().id, level)}
                    testID={"turn-verify-rerun-" + turn().id}
                  />
                ) : undefined
              }
            />
          </If>

          <If when={!running() && !error() && !turn().live && !missionId() && turn().changes.length > 0 && turn().verification === null && !!turn().runId}>
            <View class="flex-row items-center justify-end pt-1">
              <VerifyActions
                busy={() => s.verifyBusy()}
                disabled={() => s.verifyBusy() && s.verifyTurnId() !== turn().id}
                onRun={(level) => void s.runTurnVerify(turn().id, level)}
                label={t("verify.runAction")}
                testID={"turn-verify-run-" + turn().id}
              />
            </View>
          </If>

        </View>
      </View>
    </View>
  );
}
