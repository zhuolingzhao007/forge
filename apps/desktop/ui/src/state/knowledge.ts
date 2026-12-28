import { signal } from "nsh";
import { api as desktopApi } from "../api";
import type { ContextManifest, MemoryInstruction, MemoryPlaybook } from "../types";
import type { StoreCore } from "./core";

/** Memory Center slice: project knowledge, experiences, playbook and curation. */
export function createKnowledge(core: StoreCore, api = desktopApi) {
  const knowledgeInstructions = signal<MemoryInstruction[]>([]);
  const knowledgeManifest = signal<ContextManifest | null>(null);
  const memoryPlaybook = signal<MemoryPlaybook | null>(null);
  let selection = 0;
  let readSequence = 0;

  const resetKnowledge = () => {
    selection += 1;
    readSequence += 1;
    core.knowledgeItems.set([]);
    core.experiences.set([]);
    core.knowledgeBusy.set(false);
    knowledgeInstructions.set([]);
    knowledgeManifest.set(null);
    memoryPlaybook.set(null);
  };

  const loadKnowledge = async () => {
    const request = ++readSequence;
    const p = core.project();
    const current = () => request === readSequence && core.project()?.id === p?.id && core.project()?.root === p?.root;
    try {
      const data = await api("/knowledge", { project_id: p ? p.id : undefined });
      if (!current()) return;
      core.knowledgeItems.set(data.items || []);
      core.experiences.set(data.experiences || []);
      knowledgeInstructions.set(data.instructions || []);
      knowledgeManifest.set(data.lastManifest || null);
      memoryPlaybook.set(data.playbook || null);
    } catch (err) {
      if (current()) core.setNotice("读取记忆失败: " + String(err));
    }
  };

  // A completed write belongs to its original selection, including across A → B → A.
  const mutate = async (action: () => Promise<string>, failure: string, busy = false) => {
    const version = selection;
    if (busy) core.knowledgeBusy.set(true);
    try {
      const message = await action();
      if (version !== selection) return false;
      await loadKnowledge();
      if (version !== selection) return false;
      core.setNotice(message);
      return true;
    } catch (err) {
      if (version === selection) core.setNotice(failure + ": " + String(err));
      return false;
    } finally {
      if (busy && version === selection) core.knowledgeBusy.set(false);
    }
  };

  const saveKnowledge = async (
    id: string | null,
    kind: string,
    title: string,
    content: string,
    scope: "project" | "global",
  ): Promise<boolean> => {
    if (!title.trim() || !content.trim()) {
      core.setNotice("标题和内容不能为空");
      return false;
    }
    const project_id = scope === "project" ? core.project()?.id ?? null : null;
    const fields = { project_id, kind, title, content };
    return mutate(async () => {
      if (id === null) await api("/knowledge_add", fields);
      else await api("/knowledge_update", { id, ...fields });
      return id === null ? "已保存知识" : "已更新知识";
    }, id === null ? "保存知识失败" : "更新知识失败", true);
  };

  const addKnowledge = (kind: string, title: string, content: string, scope: "project" | "global" = "project") =>
    saveKnowledge(null, kind, title, content, scope);

  const updateKnowledge = (id: string, kind: string, title: string, content: string, scope: "project" | "global") =>
    saveKnowledge(id, kind, title, content, scope);

  const deleteKnowledge = async (id: string): Promise<void> => {
    await mutate(async () => {
      await api("/knowledge_delete", { id });
      return "已删除知识";
    }, "删除知识失败");
  };

  const toggleKnowledge = async (id: string, enabled: boolean): Promise<void> => {
    await mutate(async () => {
      await api("/knowledge_toggle", { id, enabled });
      return enabled ? "已启用知识" : "已停用知识";
    }, "切换知识状态失败");
  };

  const setExperienceStatus = async (id: string, status: "active" | "deprecated"): Promise<void> => {
    await mutate(async () => {
      await api("/experience_status", { id, status });
      return status === "active" ? "已启用经验" : "已停用经验";
    }, "切换经验状态失败");
  };

  const curateMemory = async (): Promise<void> => {
    const p = core.project();
    if (!p) {
      core.setNotice("请先在对话页选择项目，再整理记忆");
      return;
    }
    await mutate(async () => {
      const res = await api("/memory/curate", {
        project_id: p.id,
        use_model: true,
      });
      const proposalId = String(res.proposal?.id || "");
      const fallback = res.used_model ? "（模型整理）" : res.model_error ? "（模型回退：规则整理）" : "（规则整理）";
      return "已生成记忆手册候选 " + proposalId.slice(0, 8) + fallback + "，可在「进化中心」审批";
    }, "整理记忆失败", true);
  };

  const knowledgeFromExperience = async (id: string): Promise<void> => {
    const version = selection;
    try {
      const p = core.project();
      const res = await api("/knowledge/from_experience", {
        experience_id: id,
        project_id: p ? p.id : null,
      });
      if (version !== selection) return;
      core.setNotice(
        "已生成知识候选 " + String(res.proposal?.id || "").slice(0, 8) + "，可在「进化中心」审批",
      );
    } catch (err) {
      if (version === selection) core.setNotice("生成知识候选失败: " + String(err));
    }
  };

  return {
    resetKnowledge,
    knowledgeInstructions,
    knowledgeManifest,
    memoryPlaybook,
    loadKnowledge,
    addKnowledge,
    updateKnowledge,
    deleteKnowledge,
    toggleKnowledge,
    setExperienceStatus,
    curateMemory,
    knowledgeFromExperience,
  };
}
