import { api } from "../api";
import { attachmentMetaOf, attachmentPayloadOf } from "../lib/attachments";
import { emptyTurn, turnFromDetail } from "../lib/turns";
import type { ChatAttachment, Project, QueuedFollowUp, RunDetail, TaskRow } from "../types";
import { approvalPolicyLabel } from "../ui/format";
import type { StoreCore } from "./core";

type ChatDeps = {
  clearAttachments: () => void;
  requestPoll: () => void;
  refreshRunLists: () => Promise<void>;
  selectProject: (p: Project) => void;
};

/** Single-run chat lifecycle: sending, finishing, cancelling, loading history. */
export function createChat(core: StoreCore, deps: ChatDeps) {
  const {
    runs, projects, project, draft, busy, currentRun, selectedRun, threadId, currentPrompt, turns, followUps, live,
    attachments, nav, setNotice, teamRunning, anyBusy, modelSpec, applyDetail, resetThread, clearRunDetail,
    teamRun, teamRunId, pendingDelete, deleteBusy, deleteError, approvalPolicy, teamApprovalPolicy,
    model, thinkingLevel, settings, files, toolCalls,
  } = core;

  let turnSeq = 0;
  let followUpSeq = 0;
  let finishing = false;
  let policySeq = 0;

  const finishRun = async (rid: string) => {
    if (finishing) return;
    finishing = true;
    try {
      const detail = (await api("/events", { run_id: rid })) as RunDetail;
      if (detail.approvalPolicy) approvalPolicy.set(detail.approvalPolicy);
      if (detail.modelRef && detail.modelRef.provider && detail.modelRef.id) {
        model.set(detail.modelRef.provider + "::" + detail.modelRef.id);
      }
      if (detail.thinkingLevel) thinkingLevel.set(detail.thinkingLevel);
      const fallbackPrompt = currentPrompt();
      const turn = turnFromDetail(detail, fallbackPrompt);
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
      threadId.set(detail.threadId || threadId() || rid);
      live.set(null);
      busy.set(false);
      await deps.refreshRunLists();
    } catch (err) {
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
    } finally {
      finishing = false;
      dispatchFollowUps();
    }
  };

  /** Loads a whole task: every run in its conversation thread, oldest first. */
  const loadRun = async (taskId: string) => {
    if (anyBusy()) return;
    live.set(null);
    followUps.set([]);
    try {
      const group = runs()
        .filter((r) => (r.threadId || r.id) === taskId)
        .sort((a, b) => a.createdAt - b.createdAt);
      const runIds = group.length > 0 ? group.map((r) => r.id) : [taskId];
      const details = await Promise.all(runIds.map((id) => api("/events", { run_id: id }) as Promise<RunDetail>));
      const latest = details[details.length - 1];
      // Sidebar lists tasks from every project: opening one follows its project so
      // the composer model/project chips and follow-up workspace stay consistent.
      const taskProjectId = latest.run?.projectId || group[0]?.projectId;
      const taskProject = projects().find((p) => p.id === taskProjectId);
      if (taskProject && taskProject.id !== project()?.id) deps.selectProject(taskProject);
      const latestId = runIds[runIds.length - 1];
      selectedRun.set(latestId);
      nav.set("chat");

      // A task can contain ordinary chat runs and one or more team runs. Keep
      // both in the timeline instead of treating a team run as another task.
      const entries = details.map((detail, index) => ({ detail, id: runIds[index] }));
      const teamEntry = entries.filter((entry) => entry.detail.team !== null).pop();
      const chatEntries = entries.filter((entry) => entry.detail.team === null);
      const loadedTurns = chatEntries.map((entry) => turnFromDetail(entry.detail, ""));
      if (teamEntry?.detail.team) {
        teamRun.set(teamEntry.detail.team);
        teamRunId.set(teamEntry.id);
        teamApprovalPolicy.set(teamEntry.detail.approvalPolicy || "allow");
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
      currentRun.set(latestId);
      currentPrompt.set(latest.run?.request || loadedTurns[loadedTurns.length - 1]?.prompt || "");
      threadId.set(taskId);
      setNotice("");
    } catch (err) {
      setNotice("读取运行失败: " + String(err));
    }
  };

  /** Starts one run as a new turn; callers own the composer draft and attachments. */
  async function startTurn(prompt: string, pendingAtts: ChatAttachment[], restoreText?: string): Promise<boolean> {
    const p = project();
    if (!p) {
      setNotice("请先在对话框中选择项目");
      return false;
    }
    const tid = threadId();
    const turnId = "turn-" + Date.now() + "-" + (++turnSeq);
    currentPrompt.set(prompt);
    busy.set(true);
    finishing = false;
    currentRun.set(null);
    live.set(null);
    setNotice("");
    clearRunDetail();
    turns.update((list) => [...list, emptyTurn(turnId, prompt, pendingAtts.map(attachmentMetaOf))]);
    try {
      const res = await api("/run", {
        workspace: p.root,
        prompt,
        model: modelSpec(),
        threadId: tid || undefined,
        approvalPolicy: approvalPolicy(),
        thinkingLevel: thinkingLevel(),
        attachments: pendingAtts.map(attachmentPayloadOf),
      });
      const runThread = res.threadId || res.runId;
      currentRun.set(res.runId);
      selectedRun.set(res.runId);
      threadId.set(runThread);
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
      turns.update((list) => list.map((t) => (t.id === turnId ? { ...t, runId: res.runId } : t)));
      deps.requestPoll();
      return true;
    } catch (err) {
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

  /** Sends the next queued follow-up in the same thread once the active run has finished. */
  function dispatchFollowUps() {
    if (busy() || teamRunning() || finishing) return;
    const next = followUps()[0];
    if (!next) return;
    followUps.update((list) => list.slice(1));
    void startTurn(next.text, next.attachments);
  }

  async function send(override?: string) {
    const text = (override ?? draft()).trim();
    const pendingAtts = attachments();
    const prompt = text || (pendingAtts.length > 0 ? "请查看并处理我上传的附件" : "");
    if (!prompt || busy()) return;
    if (teamRunning()) {
      setNotice("团队任务正在执行，请等待完成或先停止团队");
      return;
    }
    if (!project()) {
      setNotice("请先在对话框中选择项目");
      return;
    }
    draft.set("");
    const ok = await startTurn(prompt, pendingAtts, text || undefined);
    if (ok) deps.clearAttachments();
  }

  /** Queues a follow-up typed while a run is active; an idle composer sends normally. */
  const queueFollowUp = () => {
    if (!busy()) {
      void send();
      return;
    }
    if (teamRunning()) {
      setNotice("团队任务正在执行，请等待完成或先停止团队");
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
    draft.set("");
    deps.clearAttachments();
    setNotice(`已加入追问队列（${followUps().length} 条），当前回复结束后自动发送`);
  };

  const removeFollowUp = (id: string) => {
    followUps.update((list) => list.filter((item) => item.id !== id));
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
    if (anyBusy()) return;
    if (!teamRunning()) {
      teamRun.set(null);
      teamRunId.set(null);
      teamApprovalPolicy.set("allow");
    }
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
      if (wasSelected) {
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
    loadRun, finishRun, send, retry, cancel, newTask, setApprovalPolicy,
    queueFollowUp, removeFollowUp,
    askDeleteTask, cancelDeleteTask, confirmDeleteTask,
  };
}
