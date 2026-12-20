import { api } from "../api";
import { attachmentMetaOf, attachmentPayloadOf } from "../lib/attachments";
import { emptyTurn, turnFromDetail } from "../lib/turns";
import type { RunDetail } from "../types";
import type { StoreCore } from "./core";

type ChatDeps = {
  clearAttachments: () => void;
  requestPoll: () => void;
  refreshRunLists: () => Promise<void>;
};

/** Single-run chat lifecycle: sending, finishing, cancelling, loading history. */
export function createChat(core: StoreCore, deps: ChatDeps) {
  const {
    runs, project, draft, busy, currentRun, selectedRun, threadId, currentPrompt, turns, live,
    attachments, nav, setNotice, teamRunning, anyBusy, modelSpec, applyDetail, resetThread, clearRunDetail,
    teamRun, teamRunId,
  } = core;

  let turnSeq = 0;
  let finishing = false;

  const finishRun = async (rid: string) => {
    if (finishing) return;
    finishing = true;
    try {
      const detail = (await api("/events", { run_id: rid })) as RunDetail;
      const fallbackPrompt = currentPrompt();
      const turn = turnFromDetail(detail, fallbackPrompt);
      turns.update((list) => {
        const idx = list.map((t) => t.live).lastIndexOf(true);
        if (idx >= 0) {
          const copy = list.slice();
          copy[idx] = turn;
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
    }
  };

  const loadRun = async (runId: string) => {
    if (anyBusy()) return;
    selectedRun.set(runId);
    nav.set("chat");
    live.set(null);
    try {
      const detail = (await api("/events", { run_id: runId })) as RunDetail;
      if (detail.team) {
        teamRun.set(detail.team);
        teamRunId.set(runId);
        applyDetail(detail);
        currentRun.set(runId);
        currentPrompt.set(detail.run?.request || "");
        turns.set([]);
        threadId.set(null);
        nav.set("team");
        setNotice("");
        return;
      }
      teamRun.set(null);
      teamRunId.set(null);
      const turn = turnFromDetail(detail, "");
      turns.set([turn]);
      applyDetail(detail);
      currentRun.set(runId);
      currentPrompt.set(turn.prompt);
      threadId.set(detail.threadId || runId);
      setNotice("");
    } catch (err) {
      setNotice("读取运行失败: " + String(err));
    }
  };

  const send = async (override?: string) => {
    const text = (override ?? draft()).trim();
    const pendingAtts = attachments();
    const prompt = text || (pendingAtts.length > 0 ? "请查看并处理我上传的附件" : "");
    if (!prompt || busy()) return;
    if (teamRunning()) {
      setNotice("团队任务正在执行，请等待完成或先停止团队");
      return;
    }
    const p = project();
    if (!p) {
      setNotice("请先点击顶部项目选择打开一个项目");
      return;
    }
    const tid = threadId();
    const turnId = "turn-" + Date.now() + "-" + (++turnSeq);
    draft.set("");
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
        attachments: pendingAtts.map(attachmentPayloadOf),
      });
      currentRun.set(res.runId);
      selectedRun.set(res.runId);
      threadId.set(res.threadId);
      deps.clearAttachments();
      runs.update((list) => [
        {
          id: res.runId,
          projectId: p.id,
          project: p.name,
          status: "executing",
          strategy: "focused",
          request: prompt,
          createdAt: Date.now(),
        },
        ...list,
      ]);
      turns.update((list) => list.map((t) => (t.id === turnId ? { ...t, runId: res.runId } : t)));
      deps.requestPoll();
    } catch (err) {
      live.set(null);
      busy.set(false);
      if (text) draft.set(text);
      turns.update((list) =>
        list.map((t) =>
          t.id === turnId ? { ...t, live: false, running: false, status: "failed", error: "启动失败: " + String(err) } : t
        )
      );
    }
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
    }
    resetThread();
    deps.clearAttachments();
    draft.set("");
    nav.set("chat");
    setNotice("描述你要完成的任务，发送即可开始");
  };

  return { loadRun, finishRun, send, retry, cancel, newTask };
}
