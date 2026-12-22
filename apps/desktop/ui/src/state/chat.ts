import { api } from "../api";
import { attachmentMetaOf, attachmentPayloadOf } from "../lib/attachments";
import { emptyTurn, turnFromDetail } from "../lib/turns";
import type { ChatAttachment, ChatTurn, LiveRun, Project, QueuedFollowUp, RunDetail, TaskRow } from "../types";
import { approvalPolicyLabel } from "../ui/format";
import type { StoreCore } from "./core";

type ChatDeps = {
  clearAttachments: () => void;
  requestPoll: () => void;
  refreshRunLists: () => Promise<void>;
  selectProject: (p: Project) => void;
};

type ThreadConfig = {
  workspace: string;
  projectId: string;
  projectName: string;
  model: { provider: string; id: string } | null;
  approvalPolicy: string;
  thinkingLevel: string;
  agent: string;
  skills: string[];
};

/** Single-run chat lifecycle: sending, finishing, cancelling, loading history, parallel tasks. */
export function createChat(core: StoreCore, deps: ChatDeps) {
  const {
    runs, projects, project, draft, busy, currentRun, selectedRun, threadId, currentPrompt, turns, followUps, live,
    activeRuns, liveRuns, attachments, nav, setNotice, taskAlerts, activeTeamRun, teamActiveRunId, modelSpec, applyDetail, resetThread, clearRunDetail,
    teamRun, teamRunId, pendingDelete, deleteBusy, deleteError, approvalPolicy, teamApprovalPolicy,
    model, thinkingLevel, agent, chatSkills, settings, files, toolCalls, runMeta,
  } = core;

  let turnSeq = 0;
  let followUpSeq = 0;
  let policySeq = 0;
  let viewSeq = 0;
  const finishingRuns = new Set<string>();
  /** Follow-up queues per thread; `followUps` mirrors the queue of the viewed thread. */
  const followUpQueues = new Map<string, QueuedFollowUp[]>();
  const threadConfigs = new Map<string, ThreadConfig>();
  let queueThread: string | null = null;

  const saveQueueFor = (thread: string | null, list: QueuedFollowUp[]) => {
    if (!thread) return;
    if (list.length > 0) followUpQueues.set(thread, list);
    else followUpQueues.delete(thread);
  };

  /** Stashes the visible follow-up queue before the view leaves its thread. */
  const stashFollowUps = () => {
    if (queueThread !== null && threadId() === queueThread) {
      saveQueueFor(queueThread, followUps());
    }
    queueThread = null;
  };

  const restoreQueue = (thread: string | null) => {
    queueThread = thread;
    followUps.set(thread ? followUpQueues.get(thread) || [] : []);
  };

  const bindQueueThread = (thread: string) => {
    if (queueThread === null) {
      queueThread = thread;
      if (followUps().length > 0) saveQueueFor(thread, followUps());
    } else if (queueThread !== thread) {
      stashFollowUps();
      queueThread = thread;
      followUps.set(followUpQueues.get(thread) || []);
    }
  };

  const addActiveRun = (rid: string) => {
    activeRuns.update((list) => (list.includes(rid) ? list : [...list, rid]));
  };

  const removeActiveRun = (rid: string) => {
    activeRuns.update((list) => list.filter((id) => id !== rid));
  };

  const threadOfRun = (rid: string, fallback?: string | null) =>
    runs().find((r) => r.id === rid)?.threadId || fallback || rid;

  const markTaskAlert = (thread: string, kind: "done" | "failed") => {
    if (threadId() === thread) return;
    taskAlerts.update((map) => ({ ...map, [thread]: kind }));
  };

  const clearTaskAlert = (thread: string) => {
    taskAlerts.update((map) => {
      if (!(thread in map)) return map;
      const next = { ...map };
      delete next[thread];
      return next;
    });
  };

  const finishRun = async (rid: string) => {
    if (finishingRuns.has(rid)) return;
    finishingRuns.add(rid);
    const view = viewSeq;
    try {
      const isCurrent = currentRun() === rid && busy();
      if (!isCurrent) {
        removeActiveRun(rid);
        await deps.refreshRunLists();
        const thread = threadOfRun(rid);
        const status = runs().find((r) => r.id === rid)?.status || "";
        markTaskAlert(thread, status === "failed" || status === "cancelled" ? "failed" : "done");
        dispatchBackgroundFollowUps(rid, thread);
        return;
      }
      const detail = (await api("/events", { run_id: rid })) as RunDetail;
      removeActiveRun(rid);
      const stillCurrent = view === viewSeq && currentRun() === rid && busy();
      if (!stillCurrent) {
        await deps.refreshRunLists();
        const thread = detail.threadId || threadOfRun(rid);
        markTaskAlert(thread, detail.run?.status === "failed" || detail.run?.status === "cancelled" ? "failed" : "done");
        dispatchBackgroundFollowUps(rid, thread);
        return;
      }
      if (detail.approvalPolicy) approvalPolicy.set(detail.approvalPolicy);
      if (detail.modelRef && detail.modelRef.provider && detail.modelRef.id) {
        model.set(detail.modelRef.provider + "::" + detail.modelRef.id);
      }
      if (detail.thinkingLevel) thinkingLevel.set(detail.thinkingLevel);
      agent.set(detail.agentId || "auto");
      chatSkills.set(detail.selectedSkills || []);
      const fallbackPrompt = currentPrompt();
      const turn = turnFromDetail(detail, fallbackPrompt);
      const activeTurnId = turns().filter((t) => t.live).slice(-1)[0]?.id || turn.id;
      turns.update((list) => {
        const idx = list.map((t) => t.live).lastIndexOf(true);
        if (idx >= 0) {
          const copy = list.slice();
          // Keep the live turn id so open trace/detail state survives the switch.
          copy[idx] = { ...turn, id: copy[idx].id };
          return copy;
        }
        return list.concat([turn]);
      });
      applyDetail(detail);
      const finishedThread = detail.threadId || threadId() || rid;
      threadId.set(finishedThread);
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
          skills: detail.selectedSkills || existing.skills,
        });
      }
      live.set(null);
      busy.set(false);
      await deps.refreshRunLists();
      if (view === viewSeq) {
        dispatchFollowUps();
        const changed = (detail.files || []).length > 0;
        const alreadyVerified = (detail.verification || []).length > 0;
        const verifyRoot =
          (detail.run?.projectId ? projects().find((p) => p.id === detail.run?.projectId)?.root : undefined) ||
          project()?.root ||
          "";
        if (changed && !alreadyVerified && verifyRoot) void autoVerifyRun(rid, verifyRoot, activeTurnId);
      } else {
        dispatchBackgroundFollowUps(rid, finishedThread);
      }
    } catch (err) {
      removeActiveRun(rid);
      if (view === viewSeq && currentRun() === rid && busy()) {
        live.set(null);
        busy.set(false);
        turns.update((list) => {
          const copy = list.slice();
          const idx = copy.map((t) => t.live).lastIndexOf(true);
          if (idx >= 0) {
            copy[idx] = { ...copy[idx], live: false, running: false, status: "failed", error: "读取运行结果失败: " + String(err) };
          }
          return copy;
        });
        await deps.refreshRunLists().catch(() => {});
        dispatchFollowUps();
      } else {
        await deps.refreshRunLists().catch(() => {});
        markTaskAlert(threadOfRun(rid), "failed");
        dispatchBackgroundFollowUps(rid);
      }
    } finally {
      finishingRuns.delete(rid);
    }
  };

  async function startBackgroundTurn(thread: string, item: QueuedFollowUp) {
    const cfg = threadConfigs.get(thread);
    if (!cfg) {
      setNotice("后台追问发送失败：找不到任务配置");
      return;
    }
    try {
      const res = await api("/run", {
        workspace: cfg.workspace,
        prompt: item.text,
        model: cfg.model,
        threadId: thread,
        approvalPolicy: cfg.approvalPolicy,
        thinkingLevel: cfg.thinkingLevel,
        agent: cfg.agent === "auto" ? undefined : cfg.agent,
        skills: cfg.skills.length > 0 ? cfg.skills : undefined,
        attachments: item.attachments.map(attachmentPayloadOf),
      });
      const runThread = res.threadId || thread;
      addActiveRun(res.runId);
      runs.update((list) => [
        {
          id: res.runId,
          projectId: cfg.projectId,
          project: cfg.projectName,
          status: "executing",
          strategy: "focused",
          request: item.text,
          createdAt: Date.now(),
          updatedAt: Date.now(),
          threadId: runThread,
        },
        ...list,
      ]);
      deps.requestPoll();
    } catch (err) {
      setNotice("后台追问发送失败: " + String(err));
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
    if (queueThread === thread) followUps.set(rest);
    void startBackgroundTurn(thread, next);
  }

  /** Loads a whole task: every run in its conversation thread, oldest first. */
  const loadRun = async (taskId: string) => {
    stashFollowUps();
    const view = ++viewSeq;
    live.set(null);
    try {
      const group = runs()
        .filter((r) => (r.threadId || r.id) === taskId)
        .sort((a, b) => a.createdAt - b.createdAt);
      const runIds = group.length > 0 ? group.map((r) => r.id) : [taskId];
      const [details, liveData] = await Promise.all([
        Promise.all(runIds.map((id) => api("/events", { run_id: id }) as Promise<RunDetail>)),
        api("/live") as Promise<{ runs?: Record<string, LiveRun> }>,
      ]);
      if (view !== viewSeq) return;
      const liveMap = liveData.runs || {};
      liveRuns.set(liveMap);
      const latest = details[details.length - 1];
      // Sidebar lists tasks from every project: opening one follows its project so
      // the composer model/project chips and follow-up workspace stay consistent.
      const taskProjectId = latest.run?.projectId || group[0]?.projectId;
      const taskProject = projects().find((p) => p.id === taskProjectId);
      if (taskProject && taskProject.id !== project()?.id) deps.selectProject(taskProject);
      if (view !== viewSeq) return;
      const latestId = runIds[runIds.length - 1];
      selectedRun.set(latestId);
      nav.set("chat");

      // A task can contain ordinary chat runs and one or more team runs. Keep
      // both in the timeline instead of treating a team run as another task.
      const entries = details.map((detail, index) => ({ detail, id: runIds[index] }));
      const teamEntry = entries.filter((entry) => entry.detail.team !== null).pop();
      const chatEntries = entries.filter((entry) => entry.detail.team === null);
      const runningEntry = chatEntries.find((entry) => liveMap[entry.id]?.running === true);
      const loadedTurns: ChatTurn[] = chatEntries.map((entry) => {
        if (runningEntry && entry.id === runningEntry.id) {
          const liveTurn = emptyTurn(
            "live-" + entry.id,
            entry.detail.run?.request || "",
            entry.detail.attachments || [],
          );
          liveTurn.runId = entry.id;
          liveTurn.status = liveMap[entry.id]?.status || "正在执行…";
          return liveTurn;
        }
        return turnFromDetail(entry.detail, "");
      });
      if (teamEntry?.detail.team) {
        const tv = teamEntry.detail.team;
        const active = activeTeamRun();
        const liveSnapshot = active && active.runId === teamEntry.id ? active : null;
        const shown = liveSnapshot || tv;
        teamRun.set(shown);
        teamRunId.set(teamEntry.id);
        teamApprovalPolicy.set(teamEntry.detail.approvalPolicy || "allow");
        if (shown.running) {
          activeTeamRun.set(shown);
          teamActiveRunId.set(teamEntry.id);
        }
      } else {
        teamRun.set(null);
        teamRunId.set(null);
        teamApprovalPolicy.set("allow");
      }
      const lastChat = chatEntries[chatEntries.length - 1];
      approvalPolicy.set(lastChat?.detail.approvalPolicy || latest.approvalPolicy || "allow");
      model.set(
        latest.modelRef && latest.modelRef.provider && latest.modelRef.id
          ? latest.modelRef.provider + "::" + latest.modelRef.id
          : settings().model || "auto",
      );
      thinkingLevel.set(latest.thinkingLevel || settings().thinkingLevel || "medium");
      agent.set(latest.agentId || "auto");
      chatSkills.set(latest.selectedSkills || []);
      turns.set(loadedTurns);
      applyDetail(latest);
      // Keep tool calls from every run of the task so team-run diffs stay reviewable.
      toolCalls.set(
        Array.from(
          new Map(details.flatMap((detail) => detail.toolCalls || []).map((c) => [c.id, c])).values(),
        ),
      );
      files.set(
        Array.from(
          new Map(
            details.flatMap((detail) => detail.files || []).map((file) => [file.path, file]),
          ).values(),
        ),
      );
      currentRun.set(runningEntry ? runningEntry.id : latestId);
      currentPrompt.set(
        runningEntry?.detail.run?.request || latest.run?.request || loadedTurns[loadedTurns.length - 1]?.prompt || "",
      );
      threadId.set(taskId);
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
          skills: latest.selectedSkills || [],
        });
      }
      if (runningEntry) {
        const lv = liveMap[runningEntry.id];
        busy.set(true);
        live.set(lv || null);
        addActiveRun(runningEntry.id);
      } else {
        busy.set(false);
        live.set(null);
      }
      setNotice("");
    } catch (err) {
      setNotice("读取运行失败: " + String(err));
    }
  };

  /** Starts one run as a new turn in the viewed task; callers own the composer draft and attachments. */
  async function startTurn(
    prompt: string,
    pendingAtts: ChatAttachment[],
    restoreText?: string,
    contextPrefix?: string,
  ): Promise<boolean> {
    const p = project();
    if (!p) {
      setNotice("请先在对话框中选择项目");
      return false;
    }
    const tid = threadId();
    const runModel = modelSpec();
    const runPolicy = approvalPolicy();
    const runThinking = thinkingLevel();
    const runAgent = agent();
    const runSkills = chatSkills();
    const view = viewSeq;
    const turnId = "turn-" + Date.now() + "-" + (++turnSeq);
    currentPrompt.set(prompt);
    busy.set(true);
    currentRun.set(null);
    live.set(null);
    setNotice("");
    clearRunDetail();
    turns.update((list) => [...list, emptyTurn(turnId, prompt, pendingAtts.map(attachmentMetaOf))]);
    try {
      const res = await api("/run", {
        workspace: p.root,
        prompt,
        model: runModel,
        threadId: tid || undefined,
        approvalPolicy: runPolicy,
        thinkingLevel: runThinking,
        agent: runAgent === "auto" ? undefined : runAgent,
        skills: runSkills.length > 0 ? runSkills : undefined,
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
        skills: runSkills,
      });
      runs.update((list) => [
        {
          id: res.runId,
          projectId: p.id,
          project: p.name,
          status: "executing",
          strategy: "focused",
          request: prompt,
          createdAt: Date.now(),
          updatedAt: Date.now(),
          threadId: runThread,
        },
        ...list,
      ]);
      if (view !== viewSeq) {
        deps.requestPoll();
        return true;
      }
      currentRun.set(res.runId);
      selectedRun.set(res.runId);
      threadId.set(runThread);
      clearTaskAlert(runThread);
      bindQueueThread(runThread);
      turns.update((list) => list.map((t) => (t.id === turnId ? { ...t, runId: res.runId } : t)));
      deps.requestPoll();
      return true;
    } catch (err) {
      if (view !== viewSeq) {
        setNotice("启动失败: " + String(err));
        return false;
      }
      live.set(null);
      busy.set(false);
      if (restoreText) draft.set(restoreText);
      turns.update((list) =>
        list.map((t) =>
          t.id === turnId ? { ...t, live: false, running: false, status: "failed", error: "启动失败: " + String(err) } : t
        )
      );
      dispatchFollowUps();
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
      setNotice("当前任务仍在执行，等待结束后再编辑或重新生成");
      return false;
    }
    const prompt = (editedPrompt !== undefined ? editedPrompt : target.prompt).trim();
    if (!prompt) {
      setNotice("消息内容不能为空");
      return false;
    }
    const context = buildForkContext(idx);
    const keepModel = model();
    const keepThinking = thinkingLevel();
    const keepAgent = agent();
    const keepSkills = chatSkills();
    const keepPolicy = approvalPolicy();
    stashFollowUps();
    viewSeq += 1;
    resetThread();
    model.set(keepModel);
    thinkingLevel.set(keepThinking);
    agent.set(keepAgent);
    chatSkills.set(keepSkills);
    approvalPolicy.set(keepPolicy);
    deps.clearAttachments();
    draft.set("");
    nav.set("chat");
    const ok = await startTurn(prompt, [], undefined, context);
    if (ok) setNotice(editedPrompt !== undefined ? "已在新分支中运行编辑后的消息" : "已在新分支中重新生成");
    return ok;
  }

  /** Continues an interrupted chat task in the same thread/Pi session. */
  const resumeInterrupted = async () => {
    const meta = runMeta();
    const tid = threadId();
    const p = project();
    if (!meta || !tid || !p || busy()) return;
    const original = meta.request || currentPrompt() || turns().slice(-1)[0]?.prompt || "";
    const prompt = original
      ? `上次任务在执行中被中断（状态：${meta.status}）。请先检查工作区和已有进度，然后继续完成原任务：${original}`
      : "上次任务在执行中被中断。请检查工作区和已有进度并继续完成任务。";
    draft.set("");
    const ok = await startTurn(prompt, []);
    if (!ok) setNotice("继续任务失败");
  };

  /** Runs L1 verification automatically after a chat turn that modified files. */
  async function autoVerifyRun(rid: string, workspace: string, turnId: string) {
    try {
      const res = await api("/verify", { workspace, run_id: rid, level: "L1" });
      const result = res.result || {};
      const item = {
        outcome: result.outcome || "inconclusive",
        level: res.level || String(result.executed_level || "L1").toUpperCase(),
        result,
      };
      turns.update((list) => list.map((t) => (t.id === turnId || t.runId === rid ? { ...t, verification: item } : t)));
      const label = item.outcome === "passed" ? "通过" : item.outcome === "failed" ? "失败" : "未得出结论";
      setNotice(`自动验证 ${label}（${item.level}）`);
    } catch (err) {
      setNotice("自动验证失败: " + String(err));
    }
  }

  /** Sends the next queued follow-up in the same thread once the active run has finished. */
  function dispatchFollowUps() {
    if (busy()) return;
    const next = followUps()[0];
    if (!next) return;
    followUps.update((list) => list.slice(1));
    if (queueThread !== null) saveQueueFor(queueThread, followUps());
    void startTurn(next.text, next.attachments);
  }

  async function send(override?: string) {
    const text = (override ?? draft()).trim();
    const pendingAtts = attachments();
    const prompt = text || (pendingAtts.length > 0 ? "请查看并处理我上传的附件" : "");
    if (!prompt || busy()) return;
    if (!project()) {
      setNotice("请先在对话框中选择项目");
      return;
    }
    draft.set("");
    const ok = await startTurn(prompt, pendingAtts, text || undefined);
    if (ok) deps.clearAttachments();
  }

  /** Queues a follow-up typed while the viewed task is running; an idle composer sends normally. */
  const queueFollowUp = () => {
    if (!busy()) {
      void send();
      return;
    }
    const text = draft().trim();
    const pendingAtts = attachments();
    const prompt = text || (pendingAtts.length > 0 ? "请查看并处理我上传的附件" : "");
    if (!prompt) return;
    const item: QueuedFollowUp = {
      id: "fu-" + Date.now() + "-" + (++followUpSeq),
      text: prompt,
      attachments: pendingAtts.map((att) => ({ ...att })),
    };
    followUps.update((list) => [...list, item]);
    if (queueThread !== null) saveQueueFor(queueThread, followUps());
    draft.set("");
    deps.clearAttachments();
    setNotice(`已加入追问队列（${followUps().length} 条），当前回复结束后自动发送`);
  };

  const removeFollowUp = (id: string) => {
    followUps.update((list) => list.filter((item) => item.id !== id));
    if (queueThread !== null) saveQueueFor(queueThread, followUps());
  };

  const retry = (prompt: string) => {
    void send(prompt);
  };

  const cancel = async () => {
    const rid = currentRun();
    if (!busy() || !rid) return;
    setNotice("正在取消…");
    try {
      await api("/cancel", { run_id: rid });
    } catch (err) {
      setNotice("取消失败: " + String(err));
    }
  };

  const newTask = () => {
    stashFollowUps();
    viewSeq += 1;
    teamRun.set(null);
    teamRunId.set(null);
    teamApprovalPolicy.set("allow");
    resetThread();
    deps.clearAttachments();
    draft.set("");
    nav.set("chat");
    setNotice("描述你要完成的任务，发送即可开始");
  };

  const askDeleteTask = (task: TaskRow) => {
    deleteError.set("");
    pendingDelete.set(task);
  };

  const cancelDeleteTask = () => {
    if (deleteBusy()) return;
    pendingDelete.set(null);
    deleteError.set("");
  };

  const confirmDeleteTask = async () => {
    const task = pendingDelete();
    if (!task || deleteBusy()) return;
    deleteBusy.set(true);
    deleteError.set("");
    try {
      await api("/task/delete", { taskId: task.id });
      const ids = new Set(runs().filter((r) => (r.threadId || r.id) === task.id).map((r) => r.id));
      const sel = selectedRun();
      const wasSelected = (sel !== null && ids.has(sel)) || threadId() === task.id || teamRunId() === task.id;
      runs.update((list) => list.filter((r) => !ids.has(r.id)));
      for (const id of ids) removeActiveRun(id);
      followUpQueues.delete(task.id);
      threadConfigs.delete(task.id);
      if (wasSelected) {
        stashFollowUps();
        teamRun.set(null);
        teamRunId.set(null);
        resetThread();
        deps.clearAttachments();
        draft.set("");
        nav.set("chat");
      }
      await deps.refreshRunLists();
      pendingDelete.set(null);
      setNotice("已删除任务");
    } catch (err) {
      deleteError.set(String(err));
    } finally {
      deleteBusy.set(false);
    }
  };

  /** Manually compacts the viewed task's persisted session and refreshes its turn with the marker. */
  const compactContext = async () => {
    const tid = threadId();
    if (!tid) {
      setNotice("请先打开一个任务");
      return;
    }
    if (busy()) {
      setNotice("请等待当前任务完成后再压缩上下文");
      return;
    }
    setNotice("正在压缩上下文…");
    try {
      const res = await api("/thread/compact", { threadId: tid });
      const latest = selectedRun();
      if (latest) {
        const detail = (await api("/events", { run_id: latest })) as RunDetail;
        const turn = turnFromDetail(detail, currentPrompt());
        turns.update((list) => {
          const copy = list.slice();
          const idx = copy.map((t) => t.runId).lastIndexOf(latest);
          if (idx >= 0) copy[idx] = { ...turn, id: copy[idx].id };
          else copy.push(turn);
          return copy;
        });
        applyDetail(detail);
      }
      const before = res.tokensBefore ? `（压缩前 ${res.tokensBefore} tokens）` : "";
      setNotice(`上下文已压缩${before}`);
    } catch (err) {
      setNotice("压缩上下文失败: " + String(err));
    }
  };

  const setApprovalPolicy = async (policy: string) => {
    if (policy === approvalPolicy()) return;
    const prev = approvalPolicy();
    const tid = threadId();
    const seq = ++policySeq;
    approvalPolicy.set(policy);
    try {
      if (tid) await api("/thread/policy", { threadId: tid, policy });
      if (seq !== policySeq || threadId() !== tid) return;
      setNotice(`审批策略已切换为「${approvalPolicyLabel(policy)}」（仅本次对话）`);
    } catch (err) {
      if (seq !== policySeq || threadId() !== tid || approvalPolicy() !== policy) return;
      approvalPolicy.set(prev);
      setNotice("保存审批策略失败: " + String(err));
    }
  };

  return {
    loadRun, finishRun, send, retry, cancel, newTask, setApprovalPolicy, compactContext, resumeInterrupted,
    forkFromTurn,
    queueFollowUp, removeFollowUp, stashFollowUps,
    askDeleteTask, cancelDeleteTask, confirmDeleteTask,
  };
}
