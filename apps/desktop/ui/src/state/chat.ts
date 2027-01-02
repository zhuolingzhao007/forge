import { api as desktopApi } from "../api";
import { t } from "../i18n";
import { attachmentMetaOf, attachmentPayloadOf } from "../lib/attachments";
import { emptyTurn, turnFromDetail, unsavedTurn } from "../lib/turns";
import type { ChatAttachment, ChatTurn, LiveRun, Project, QueuedFollowUp, RunDetail } from "../types";
import { approvalPolicyLabel } from "../lib/labels";
import type { StoreCommands, StoreCore } from "./core";
import type { ConversationCommands } from "./conversation";
import type { AgentLane } from "../types/agentTeam";
import type { ProjectSelection } from "./settings";
import type { PlanSource } from "../api/generated";
import { createTaskDeletion } from "./taskDeletion";
import { isLatestVerifyToken, nextVerifyToken, verifyRun } from "./verification"; import { allowsTeamExecution, normalizeScope } from "../lib/scope";
type ChatDeps = ProjectSelection & {
  clearAttachments: () => void;
  resetMission: () => void;
  forgetDelegations: (thread: string) => void;
  openDelegation: (id: string, runId: string) => Promise<void>;
};
type ThreadConfig = {
  workspace: string;
  projectId: string;
  projectName: string;
  model: { provider: string; id: string } | null;
  approvalPolicy: string;
  thinkingLevel: string;
  agent: string;
};

function isTerminal(status: string) {
  return status === "completed" || status === "failed" || status === "cancelled";
}

type ChatContext = Pick<StoreCore,
  "runs" | "projects" | "project" | "draft" | "busy" | "currentRun" | "selectedRun" | "threadId" |
  "currentPrompt" | "turns" | "followUps" | "live" | "activeRuns" | "liveRuns" | "attachments" |
  "nav" | "setNotice" | "taskAlerts" | "modelSpec" | "approvalPolicy" | "executionMode" |
  "teamPipeline" | "missionConfirmMode" | "model" | "thinkingLevel" | "agent" | "settings" |
  "files" | "toolCalls" | "runMeta" | "activeDelegation" | "selectedMissionId" |
  "pendingDelete" | "taskDeleteBusy" | "taskDeleteError" |
  "navigate" | "setDraft" | "setExecutionMode" | "setTeamPipeline" | "setAgent" |
  "setModel" | "setThinkingLevel" | "setApprovalPolicy" | "addRun" | "addActiveRun" |
  "removeActiveRun" | "setTaskAlert" | "removeTaskAlert" | "setLiveRun" |
  "replaceVerification" | "removeRuns" | "removeActiveRuns" | "removeLiveRuns"
> & {
  commands: Pick<StoreCommands,
    "contextUsage" | "events" | "files" | "plan" | "report" | "runMeta" | "toolCalls" |
    "usage" | "pendingDelete" | "taskDeleteBusy" | "taskDeleteError"
  >;
};

/** Single-run chat lifecycle: sending, finishing, cancelling, loading history, parallel tasks. */
export function createChat(core: ChatContext, deps: ChatDeps, conversation: ConversationCommands, api = desktopApi) {
  const commands = core.commands;
  const {
    runs, projects, project, draft, busy, currentRun, selectedRun, threadId, currentPrompt, turns, followUps, live,
    activeRuns, liveRuns, attachments, nav, setNotice, taskAlerts, modelSpec,
    approvalPolicy, executionMode, teamPipeline, missionConfirmMode,
    model, thinkingLevel, agent, settings, files, toolCalls, runMeta,
  } = core;

  let turnSeq = 0;
  let followUpSeq = 0;
  let policySeq = 0;
  let viewSeq = 0;
  const finishingRuns = new Set<string>();
  const syncFailures = new Map<string, number>();
  /** Follow-up queues per thread; `followUps` mirrors the queue of the viewed thread. */
  const followUpQueues = new Map<string, QueuedFollowUp[]>();
  const threadConfigs = new Map<string, ThreadConfig>();
  let queueThread: string | null = null;

  const saveQueueFor = (thread: string | null, list: readonly QueuedFollowUp[]) => {
    if (!thread) return;
    if (list.length > 0) followUpQueues.set(thread, [...list]);
    else followUpQueues.delete(thread);
  };

  /** Stashes the visible follow-up queue before the view leaves its thread. */
  const stashFollowUps = () => {
    if (queueThread !== null && threadId() === queueThread) {
      saveQueueFor(queueThread, followUps());
    }
    queueThread = null;
  };

  const applyDetail = (detail: RunDetail | null) => {
    commands.events.set(detail?.events || []);
    commands.toolCalls.set(detail?.toolCalls || []);
    commands.files.set(detail?.files || []);
    commands.report.set(detail?.report || null);
    core.replaceVerification(detail?.verification || []);
    commands.plan.set(detail?.plan || null);
    commands.runMeta.set(detail?.run || null);
    commands.usage.set(detail?.usage || null);
    commands.contextUsage.set(detail?.contextUsage || null);
  };

  const resetChat = () => {
    deps.resetMission();
    core.setExecutionMode("auto");
    core.setTeamPipeline("quick");
    stashFollowUps();
    viewSeq += 1;
    conversation.reset();
    core.setApprovalPolicy(settings().defaultApprovalPolicy || "allow");
    core.setModel(settings().model || "auto");
    core.setThinkingLevel(settings().thinkingLevel || "medium");
    core.setAgent("auto");
    applyDetail(null);
    deps.clearAttachments();
  };

  const restoreQueue = (thread: string | null) => {
    queueThread = thread;
    conversation.restoreFollowUps(thread ? followUpQueues.get(thread) || [] : []);
  };

  const bindQueueThread = (thread: string) => {
    if (queueThread === null) {
      queueThread = thread;
      if (followUps().length > 0) saveQueueFor(thread, followUps());
    } else if (queueThread !== thread) {
      stashFollowUps();
      queueThread = thread;
      conversation.restoreFollowUps(followUpQueues.get(thread) || []);
    }
  };

  const addActiveRun = (rid: string) => {
    core.addActiveRun(rid);
  };

  const removeActiveRun = (rid: string) => {
    core.removeActiveRun(rid);
  };

  const threadOfRun = (rid: string, fallback?: string | null) =>
    runs().find((r) => r.id === rid)?.threadId || fallback || rid;

  const markTaskAlert = (thread: string, kind: "done" | "failed") => {
    if (threadId() === thread) return;
    core.setTaskAlert(thread, kind);
  };

  const clearTaskAlert = (thread: string) => {
    core.removeTaskAlert(thread);
  };

  const finishRun = async (rid: string) => {
    if (finishingRuns.has(rid)) return;
    finishingRuns.add(rid);
    const view = viewSeq;
    try {
      const detail = await api("/events", { run_id: rid });
      // If the same run reopened while history was loading, its new view
      // still needs a terminal read before we can drop the active ID.
      if (view !== viewSeq && currentRun() === rid && busy()) return;
      const status = detail.run?.status || "";
      const terminal = isTerminal(status);
      const paused = status === "paused";
      if (!terminal && !paused) {
        syncFailures.delete(rid);
        return;
      }
      syncFailures.delete(rid);
      removeActiveRun(rid);
      const isCurrent = view === viewSeq && currentRun() === rid && busy();
      if (isCurrent && detail.run?.missionId && core.selectedMissionId() !== detail.run.missionId) {
        void deps.openDelegation(detail.run.missionId, rid);
      }
      if (!isCurrent) {
        await deps.refreshRunLists();
        const thread = detail.threadId || threadOfRun(rid);
        if (terminal) {
          markTaskAlert(thread, status === "failed" || status === "cancelled" ? "failed" : "done");
          dispatchBackgroundFollowUps(rid, thread);
        }
        return;
      }
      if (paused) {
        const turn = turnFromDetail(detail, currentPrompt());
        conversation.finishTurn(turn);
        applyDetail(detail);
        conversation.settleRun(detail.threadId || threadId() || rid);
        await deps.refreshRunLists();
        return;
      }
      if (detail.approvalPolicy) core.setApprovalPolicy(detail.approvalPolicy);
      if (detail.modelRef && detail.modelRef.provider && detail.modelRef.id) {
        core.setModel(detail.modelRef.provider + "::" + detail.modelRef.id);
      }
      if (detail.thinkingLevel) core.setThinkingLevel(detail.thinkingLevel);
      core.setAgent(detail.agentId || "auto");
      const fallbackPrompt = currentPrompt();
      const turn = turnFromDetail(detail, fallbackPrompt);
      const activeTurnId = turns().filter((t) => t.live).slice(-1)[0]?.id || turn.id;
      conversation.finishTurn(turn);
      applyDetail(detail);
      const finishedThread = detail.threadId || threadId() || rid;
      conversation.settleRun(finishedThread);
      const existing = threadConfigs.get(finishedThread);
      if (existing) {
        threadConfigs.set(finishedThread, {
          ...existing,
          model: detail.modelRef && detail.modelRef.provider && detail.modelRef.id
            ? { provider: detail.modelRef.provider, id: detail.modelRef.id }
            : existing.model,
          approvalPolicy: detail.approvalPolicy || existing.approvalPolicy,
          thinkingLevel: detail.thinkingLevel || existing.thinkingLevel,
          agent: detail.agentId || existing.agent,
        });
      }
      await deps.refreshRunLists();
      if (view === viewSeq) {
        dispatchFollowUps();
        const changed = (detail.files || []).length > 0;
        const alreadyVerified = (detail.verification || []).length > 0;
        const workspace = detail.run?.projectId ? projects().find((p) => p.id === detail.run?.projectId) : project();
        if (changed && !detail.run?.missionId && !alreadyVerified && workspace) void autoVerifyRun(rid, workspace, activeTurnId);
      } else {
        dispatchBackgroundFollowUps(rid, finishedThread);
      }
    } catch {
      const failures = (syncFailures.get(rid) || 0) + 1;
      syncFailures.set(rid, failures);
      if (failures >= 5 && view === viewSeq && currentRun() === rid && busy()) {
        setNotice(t("error.runSyncStalled"));
      }
    } finally {
      finishingRuns.delete(rid);
    }
  };

  /** A run finished executing but its result could not be committed; stop busy
   *  polling and keep the streamed text plus the save diagnostic visible. */
  const finishSaveFailure = async (rid: string, lv: LiveRun) => {
    removeActiveRun(rid);
    conversation.failSave(rid, lv);
    await deps.refreshRunLists().catch(() => {});
  };

  async function startBackgroundTurn(thread: string, item: QueuedFollowUp) {
    const cfg = threadConfigs.get(thread);
    if (!cfg) {
      setNotice(t("error.followUpConfigMissing"));
      return;
    }
    try {
      const res = await api("/run", {
        workspace: cfg.workspace,
        projectId: cfg.projectId,
        prompt: item.text,
        executionMode: item.executionMode,
        model: cfg.model,
        threadId: thread,
        approvalPolicy: cfg.approvalPolicy,
        thinkingLevel: cfg.thinkingLevel,
        agent: cfg.agent === "auto" ? undefined : cfg.agent,
        skills: item.skills && item.skills.length > 0 ? item.skills : undefined,
        attachments: item.attachments.map(attachmentPayloadOf),
      });
      const runThread = res.threadId || thread;
      addActiveRun(res.runId);
      core.addRun({
        id: res.runId,
        projectId: cfg.projectId,
        project: cfg.projectName,
        status: "executing",
        strategy: "focused",
        request: item.text,
        createdAt: Date.now(),
        updatedAt: Date.now(),
        threadId: runThread,
      });
    } catch (err) {
      setNotice(t("error.followUpFailed") + String(err));
      const rest = followUpQueues.get(thread) || [];
      followUpQueues.set(thread, [item, ...rest]);
    }
  }

  function dispatchBackgroundFollowUps(rid: string, knownThread?: string | null) {
    const thread = threadOfRun(rid, knownThread);
    if (!thread) return;
    const list = followUpQueues.get(thread);
    if (!list || list.length === 0) return;
    const [next, ...rest] = list;
    if (rest.length > 0) followUpQueues.set(thread, rest);
    else followUpQueues.delete(thread);
    if (queueThread === thread) conversation.restoreFollowUps(rest);
    void startBackgroundTurn(thread, next);
  }

  /** Loads a whole task: every run in its conversation thread, oldest first. */
  const loadRun = async (taskId: string, isCurrent = () => true) => {
    stashFollowUps();
    const view = ++viewSeq;
    deps.resetMission();
    core.setExecutionMode("auto");
    core.setTeamPipeline("quick");
    conversation.beginHistory();
    try {
      const group = runs()
        .filter((r) => (r.threadId || r.id) === taskId)
        .sort((a, b) => a.createdAt - b.createdAt);
      const runIds = group.length > 0 ? group.map((r) => r.id) : [taskId];
      // A terminal frame is published after commit. Read history after that frame.
      const liveData = await api("/live", { runIds });
      if (view !== viewSeq || !isCurrent()) return;
      const details = await Promise.all(runIds.map((id) => api("/events", { run_id: id })));
      if (view !== viewSeq || !isCurrent()) return;
      const liveMap = liveData.runs || {};
      const latest = details[details.length - 1];
      // Sidebar lists tasks from every project: opening one follows its project so
      // the composer model/project chips and follow-up workspace stay consistent.
      const taskProjectId = latest.run?.projectId || group[0]?.projectId;
      const taskProject = projects().find((p) => p.id === taskProjectId);
      if (taskProject) deps.selectProject(taskProject);
      const latestId = runIds[runIds.length - 1];
      conversation.selectRun(latestId);
      core.navigate("chat");

      const entries = details.map((detail, index) => {
        const id = runIds[index];
        const status = detail.run?.status || "";
        // A recovered or completed run supersedes the old in-memory frame.
        const snapshot = isTerminal(status) || status === "paused" ? undefined : liveMap[id];
        return { detail, id, snapshot };
      });
      const runningEntry = entries.find((entry) => entry.snapshot?.running);
      const loadedTurns: ChatTurn[] = entries.map((entry) => {
        if (runningEntry && entry.id === runningEntry.id) {
          const liveTurn = emptyTurn(
            "live-" + entry.id,
            entry.detail.run?.request || "",
            entry.detail.attachments || [],
          );
          liveTurn.runId = entry.id;
          liveTurn.missionId = entry.snapshot?.missionId || entry.detail.run?.missionId;
          liveTurn.status = liveMap[entry.id]?.status || t("status.executing");
          return liveTurn;
        }
        const saved = turnFromDetail(entry.detail, "");
        return entry.snapshot?.saveFailed ? unsavedTurn(saved, entry.snapshot) : saved;
      });
      core.setApprovalPolicy(latest.approvalPolicy || "allow");
      core.setModel(
        latest.modelRef && latest.modelRef.provider && latest.modelRef.id
          ? latest.modelRef.provider + "::" + latest.modelRef.id
          : settings().model || "auto",
      );
      core.setThinkingLevel(latest.thinkingLevel || settings().thinkingLevel || "medium");
      core.setAgent(latest.agentId || "auto");
      conversation.restoreHistory(loadedTurns);
      applyDetail(latest);
      // Keep tool calls from every run of the task so team-run diffs stay reviewable.
      commands.toolCalls.set(
        Array.from(
          new Map(details.flatMap((detail) => detail.toolCalls || []).map((c) => [c.id, c])).values(),
        ),
      );
      commands.files.set(
        Array.from(
          new Map(
            details.flatMap((detail) => detail.files || []).map((file) => [file.path, file]),
          ).values(),
        ),
      );
      conversation.restoreSession({
        runId: runningEntry ? runningEntry.id : latestId,
        prompt: runningEntry?.detail.run?.request || latest.run?.request || loadedTurns.at(-1)?.prompt || "",
        thread: taskId,
        frame: runningEntry ? liveMap[runningEntry.id] || null : null,
      });
      restoreQueue(taskId);
      clearTaskAlert(taskId);
      if (taskProject) {
        const mr = latest.modelRef && latest.modelRef.provider && latest.modelRef.id
          ? { provider: latest.modelRef.provider, id: latest.modelRef.id }
          : null;
        threadConfigs.set(taskId, {
          workspace: taskProject.root,
          projectId: taskProject.id,
          projectName: taskProject.name,
          model: mr,
          approvalPolicy: latest.approvalPolicy || "allow",
          thinkingLevel: latest.thinkingLevel || settings().thinkingLevel || "medium",
          agent: latest.agentId || "auto",
        });
      }
      if (runningEntry) {
        const lv = liveMap[runningEntry.id];
        core.setLiveRun(runningEntry.id, lv);
        addActiveRun(runningEntry.id);
      }
      setNotice("");
      const linked = loadedTurns.at(-1)?.missionId;
      if (linked) await deps.openDelegation(linked, latestId);
    } catch (err) {
      if (view === viewSeq && isCurrent()) setNotice(t("error.runLoadFailed") + String(err));
    }
  };

  /** Starts one run as a new turn in the viewed task; callers own the composer draft and attachments. */
  async function startTurn(
    prompt: string,
    pendingAtts: ChatAttachment[],
    restoreText?: string,
    contextPrefix?: string,
    skillIds?: string[],
    options: { planSource?: PlanSource; queued?: QueuedFollowUp } = {},
  ): Promise<boolean> {
    if (busy() || core.activeDelegation()) return false;
    const p = project();
    if (!p) {
      setNotice(t("composer.selectProjectFirst"));
      return false;
    }
    const tid = threadId();
    const runModel = modelSpec();
    const runPolicy = approvalPolicy();
    const runThinking = thinkingLevel();
    const runAgent = agent();
    const scope = normalizeScope(settings().scope);
    const mode = !allowsTeamExecution(scope) && (options.planSource || (options.queued?.executionMode || executionMode()) === "team") ? "auto" : options.planSource ? "team" : options.queued?.executionMode || executionMode();
    deps.resetMission();
    const view = viewSeq;
    const turnId = "turn-" + Date.now() + "-" + (++turnSeq);
    conversation.beginTurn(emptyTurn(turnId, prompt, pendingAtts.map(attachmentMetaOf)));
    setNotice("");
    applyDetail(null);
    try {
      const res = await api("/run", {
        workspace: p.root,
        projectId: p.id,
        prompt,
        model: runModel,
        executionMode: mode,
        planSource: allowsTeamExecution(scope) ? options.planSource : undefined,
        confirmMode: mode === "single" ? undefined : missionConfirmMode(),
        pipeline: mode === "team" ? teamPipeline() : undefined,
        threadId: tid || undefined,
        approvalPolicy: runPolicy,
        thinkingLevel: runThinking,
        agent: runAgent === "auto" ? undefined : runAgent,
        skills: skillIds && skillIds.length > 0 ? skillIds : undefined,
        contextPrefix: contextPrefix && contextPrefix.trim() !== "" ? contextPrefix : undefined,
        attachments: pendingAtts.map(attachmentPayloadOf),
      });
      const runThread = res.threadId || res.runId;
      addActiveRun(res.runId);
      threadConfigs.set(runThread, {
        workspace: p.root,
        projectId: p.id,
        projectName: p.name,
        model: runModel,
        approvalPolicy: runPolicy,
        thinkingLevel: runThinking,
        agent: runAgent,
      });
      core.addRun({
        id: res.runId,
        projectId: p.id,
        project: p.name,
        status: "executing",
        strategy: "focused",
        request: prompt,
        createdAt: Date.now(),
        updatedAt: Date.now(),
        threadId: runThread,
      });
      if (view !== viewSeq) return true;
      if (mode === "team") core.setExecutionMode("auto");
      conversation.acceptTurn(turnId, res.runId, runThread);
      clearTaskAlert(runThread);
      bindQueueThread(runThread);
      return true;
    } catch (err) {
      if (view !== viewSeq) {
        setNotice(t("error.startFailed") + String(err));
        return false;
      }
      if (restoreText) core.setDraft(restoreText);
      const failMsg = t("error.startFailed") + String(err);
      conversation.failTurn(turnId, failMsg);
      if (options.queued && tid) {
        conversation.retryFollowUp(options.queued);
        saveQueueFor(tid, followUps());
      } else {
        dispatchFollowUps();
      }
      return false;
    }
  }

  const clipText = (text: string, max: number): string =>
    text.length > max ? text.slice(0, max) + "…" : text;

  function buildForkContext(beforeIndex: number): string {
    const parts: string[] = [];
    for (const turn of turns().slice(0, beforeIndex)) {
      if (turn.live) continue;
      const user = turn.prompt.trim();
      if (!user) continue;
      const answer = turn.blocks
        .filter((b) => b.kind === "text")
        .map((b) => (b as { kind: "text"; text: string }).text)
        .join("")
        .trim();
      parts.push(`User: ${clipText(user, 1200)}\nAssistant: ${clipText(answer, 1600) || "(no text reply)"}`);
    }
    let context = parts.join("\n\n");
    if (context.length > 6000) context = context.slice(context.length - 6000);
    return context;
  }

  /**
   * Branches the conversation before `turnId` into a new independent task.
   * Without `editedPrompt` it regenerates the same request; with it, the user edited the message.
   * The original task stays untouched.
   */
  async function forkFromTurn(turnId: string, editedPrompt?: string): Promise<boolean> {
    const list = turns();
    const idx = list.findIndex((t) => t.id === turnId);
    if (idx < 0) return false;
    const target = list[idx];
    if (target.live) {
      setNotice(t("chat.taskRunningEditHint"));
      return false;
    }
    const prompt = (editedPrompt !== undefined ? editedPrompt : target.prompt).trim();
    if (!prompt) {
      setNotice(t("chat.emptyMessageError"));
      return false;
    }
    const context = buildForkContext(idx);
    const keepModel = model();
    const keepThinking = thinkingLevel();
    const keepAgent = agent();
    const keepPolicy = approvalPolicy();
    resetChat();
    core.setModel(keepModel);
    core.setThinkingLevel(keepThinking);
    core.setAgent(keepAgent);
    core.setApprovalPolicy(keepPolicy);
    core.setDraft("");
    core.navigate("chat");
    const ok = await startTurn(prompt, [], undefined, context);
    if (ok) setNotice(editedPrompt !== undefined ? t("chat.editedMessageBranchNote") : t("status.regeneratedNewBranch"));
    return ok;
  }

  /** Continues an interrupted chat task in the same thread/Pi session. */
  const resumeInterrupted = async () => {
    const meta = runMeta();
    const tid = threadId();
    const p = project();
    if (!meta || !tid || !p || busy() || core.activeDelegation()) return;
    const original = meta.request || currentPrompt() || turns().slice(-1)[0]?.prompt || "";
    const prompt = original
      ? `上次任务在执行中被中断（状态：${meta.status}）。请先检查工作区和已有进度，然后继续完成原任务：${original}`
      : "上次任务在执行中被中断。请检查工作区和已有进度并继续完成任务。";
    core.setDraft("");
    const ok = await startTurn(prompt, []);
    if (!ok) setNotice(t("error.resumeTaskFailed"));
  };

  /** Runs L1 verification automatically after a chat turn that modified files. */
  async function autoVerifyRun(rid: string, workspace: Project, turnId: string) {
    const view = viewSeq;
    const token = nextVerifyToken();
    try {
      const item = await verifyRun(workspace, rid, "L1");
      if (view !== viewSeq || !isLatestVerifyToken(token)) return;
      conversation.recordVerification(turnId, rid, item);
      const label = item.outcome === "passed" ? t("status.passedLabel") : item.outcome === "failed" ? t("status.failedTitle") : t("status.inconclusiveLabel");
      setNotice(t("verify.autoVerifyLabel", { label, level: item.level }));
    } catch (err) {
      if (view === viewSeq) setNotice(t("verify.autoFailed") + String(err));
    }
  }

  /** Sends the next queued follow-up in the same thread once the active run has finished. */
  function dispatchFollowUps() {
    if (busy() || core.activeDelegation() || queueThread !== threadId()) return;
    const next = followUps()[0];
    if (!next) return;
    conversation.shiftFollowUp();
    if (queueThread !== null) saveQueueFor(queueThread, followUps());
    void startTurn(next.text, next.attachments, undefined, undefined, next.skills, { queued: next });
  }

  async function send(override?: string, skillIds?: string[]) {
    const text = (override ?? draft()).trim();
    const pendingAtts = attachments();
    const prompt = text || (pendingAtts.length > 0 ? "请查看并处理我上传的附件" : "");
    if (!prompt || busy() || core.activeDelegation()) return;
    if (!project()) {
      setNotice(t("composer.selectProjectFirst"));
      return;
    }
    core.setDraft("");
    const ok = await startTurn(prompt, pendingAtts, text || undefined, undefined, skillIds);
    if (ok && attachments() === pendingAtts) deps.clearAttachments();
  }

  /** Queues a follow-up typed while the viewed task is running; an idle composer sends normally. */
  const queueFollowUp = (skillIds?: string[]) => {
    if (!busy() && !core.activeDelegation()) {
      void send(undefined, skillIds);
      return;
    }
    const text = draft().trim();
    const pendingAtts = attachments();
    const prompt = text || (pendingAtts.length > 0 ? "请查看并处理我上传的附件" : "");
    if (!prompt) return;
    const item: QueuedFollowUp = {
      id: "fu-" + Date.now() + "-" + (++followUpSeq),
      text: prompt,
      executionMode: executionMode() === "single" ? "single" : "auto",
      attachments: pendingAtts.map((att) => ({ ...att })),
      skills: skillIds && skillIds.length > 0 ? [...skillIds] : undefined,
    };
    conversation.enqueueFollowUp(item);
    if (queueThread !== null) saveQueueFor(queueThread, followUps());
    core.setDraft("");
    deps.clearAttachments();
    setNotice(t("chat.followUpQueued", { n: followUps().length }));
  };

  const removeFollowUp = (id: string) => {
    conversation.removeFollowUp(id);
    if (queueThread !== null) saveQueueFor(queueThread, followUps());
  };

  const delegatePlan = async (turn: ChatTurn) => {
    if (!allowsTeamExecution(normalizeScope(settings().scope))) return;
    if (busy() || core.activeDelegation() || !turn.runId || !turn.plan?.plan || turn.plan.delegated) return;
    const planSource = { runId: turn.runId, revision: turn.plan.revision };
    const view = viewSeq;
    const prompt = turn.plan.plan.objective || turn.prompt;
    const ok = await startTurn(prompt, [], undefined, undefined, turn.skills, { planSource });
    if (!ok || view !== viewSeq) return;
    conversation.markDelegated(turn.runId);
  };

  const retry = (prompt: string) => {
    void send(prompt);
  };

  const cancel = async () => {
    const rid = currentRun();
    if (!busy() || !rid) return;
    setNotice(t("status.cancelling"));
    try {
      await api("/cancel", { run_id: rid });
    } catch (err) {
      setNotice(t("error.cancelFailed") + String(err));
    }
  };

  const newTask = () => {
    resetChat();
    core.setDraft("");
    core.navigate("chat");
    setNotice(t("chat.taskInputHint"));
  };

  /** Manually compacts the viewed task's persisted session and refreshes its turn with the marker. */
  const compactContext = async () => {
    const tid = threadId();
    if (!tid) {
      setNotice(t("mission.openTaskFirst"));
      return;
    }
    if (busy() || core.activeDelegation()) {
      setNotice(t("chat.compactWaitHint"));
      return;
    }
    const view = viewSeq;
    setNotice(t("status.compactingContext"));
    try {
      const res = await api("/thread/compact", { threadId: tid });
      if (view !== viewSeq) return;
      const latest = selectedRun();
      if (latest) {
        const detail = await api("/events", { run_id: latest });
        if (view !== viewSeq || selectedRun() !== latest) return;
        const turn = turnFromDetail(detail, currentPrompt());
        conversation.refreshTurn(latest, turn);
        applyDetail(detail);
      }
      const before = res.tokensBefore ? t("chat.preCompactTokens", { n: res.tokensBefore }) : "";
      setNotice(t("status.contextCompacted", { before }));
    } catch (err) {
      if (view === viewSeq) setNotice(t("error.compactContextFailed") + String(err));
    }
  };

  const setApprovalPolicy = async (policy: string) => {
    if (policy === approvalPolicy()) return;
    const prev = approvalPolicy();
    const tid = threadId();
    const seq = ++policySeq;
    core.setApprovalPolicy(policy);
    try {
      if (tid) await api("/thread/policy", { threadId: tid, policy });
      if (seq !== policySeq || threadId() !== tid) return;
      setNotice(t("chat.approvalPolicySwitched", { label: approvalPolicyLabel(policy) }));
    } catch (err) {
      if (seq !== policySeq || threadId() !== tid || approvalPolicy() !== policy) return;
      core.setApprovalPolicy(prev);
      setNotice(t("error.saveApprovalPolicyFailed") + String(err));
    }
  };

  const forgetThread = (thread: string, ids: Set<string>) => {
    deps.forgetDelegations(thread);
    followUpQueues.delete(thread);
    threadConfigs.delete(thread);
    for (const id of ids) {
      finishingRuns.delete(id);
      syncFailures.delete(id);
    }
  };

  const openAgentConversation = async (lane: AgentLane, isCurrent: () => boolean) => {
    if (!isCurrent()) return;
    // Stash this thread's queue and invalidate pending reads before replacing its view.
    resetChat();
    core.setDraft("");
    core.navigate("chat");
    core.setAgent(lane.agentId);
    conversation.openEmptyThread(lane.threadId);
    const hasRuns = runs().some((run) => (run.threadId || run.id) === lane.threadId);
    if (hasRuns) {
      const loading = loadRun(lane.threadId, isCurrent);
      const view = viewSeq;
      await loading;
      if (!isCurrent() || view !== viewSeq) return;
    }
    core.setAgent(lane.agentId);
    core.navigate("chat");
  };

  const viewVersion = () => viewSeq;

  return {
    loadRun, finishRun, send, retry, cancel, newTask, openAgentConversation, setApprovalPolicy, compactContext, resumeInterrupted,
    forkFromTurn, delegatePlan,
    queueFollowUp, removeFollowUp, resetChat,
    ...createTaskDeletion(core, forgetThread, resetChat, deps.refreshRunLists),
    viewVersion, finishSaveFailure, dispatchFollowUps,
  };
}
