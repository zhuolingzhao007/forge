import { signal } from "nsh";
import { api } from "../api";
import type { ContextManifest, MemoryInstruction, MemoryPlaybook } from "../types";
import type { StoreCore } from "./core";

/** Memory Center slice: project knowledge, experiences, playbook and curation. */
export function createKnowledge(core: StoreCore) {
  const knowledgeInstructions = signal<MemoryInstruction[]>([]);
  const knowledgeManifest = signal<ContextManifest | null>(null);
  const memoryPlaybook = signal<MemoryPlaybook | null>(null);

  const loadKnowledge = async () => {
    try {
      const p = core.project();
      const data = await api("/knowledge", { project_id: p ? p.id : undefined });
      core.knowledgeItems.set(data.items || []);
      core.experiences.set(data.experiences || []);
      knowledgeInstructions.set(data.instructions || []);
      knowledgeManifest.set(data.lastManifest || null);
      memoryPlaybook.set(data.playbook || null);
    } catch (err) {
      core.setNotice("读取记忆失败: " + String(err));
    }
  };

  const knowledgePayload = (scope: "project" | "global") => {
    const p = core.project();
    return scope === "project" && p ? p.id : null;
  };

  const addKnowledge = async (
    kind: string,
    title: string,
    content: string,
    scope: "project" | "global" = "project",
  ): Promise<boolean> => {
    if (!title.trim() || !content.trim()) {
      core.setNotice("标题和内容不能为空");
      return false;
    }
    core.knowledgeBusy.set(true);
    try {
      await api("/knowledge_add", {
        project_id: knowledgePayload(scope),
        kind,
        title,
        content,
      });
      await loadKnowledge();
      core.setNotice("已保存知识");
      return true;
    } catch (err) {
      core.setNotice("保存知识失败: " + String(err));
      return false;
    } finally {
      core.knowledgeBusy.set(false);
    }
  };

  const updateKnowledge = async (
    id: string,
    kind: string,
    title: string,
    content: string,
    scope: "project" | "global",
  ): Promise<boolean> => {
    if (!title.trim() || !content.trim()) {
      core.setNotice("标题和内容不能为空");
      return false;
    }
    core.knowledgeBusy.set(true);
    try {
      await api("/knowledge_update", {
        id,
        project_id: knowledgePayload(scope),
        kind,
        title,
        content,
      });
      await loadKnowledge();
      core.setNotice("已更新知识");
      return true;
    } catch (err) {
      core.setNotice("更新知识失败: " + String(err));
      return false;
    } finally {
      core.knowledgeBusy.set(false);
    }
  };

  const deleteKnowledge = async (id: string): Promise<void> => {
    try {
      await api("/knowledge_delete", { id });
      await loadKnowledge();
      core.setNotice("已删除知识");
    } catch (err) {
      core.setNotice("删除知识失败: " + String(err));
    }
  };

  const toggleKnowledge = async (id: string, enabled: boolean): Promise<void> => {
    try {
      await api("/knowledge_toggle", { id, enabled });
      await loadKnowledge();
      core.setNotice(enabled ? "已启用知识" : "已停用知识");
    } catch (err) {
      core.setNotice("切换知识状态失败: " + String(err));
    }
  };

  const setExperienceStatus = async (id: string, status: "active" | "deprecated"): Promise<void> => {
    try {
      await api("/experience_status", { id, status });
      await loadKnowledge();
      core.setNotice(status === "active" ? "已启用经验" : "已停用经验");
    } catch (err) {
      core.setNotice("切换经验状态失败: " + String(err));
    }
  };

  const curateMemory = async (): Promise<void> => {
    const p = core.project();
    if (!p) {
      core.setNotice("请先在对话页选择项目，再整理记忆");
      return;
    }
    core.knowledgeBusy.set(true);
    try {
      const res = await api("/memory/curate", {
        project_id: p.id,
        use_model: true,
      });
      const proposalId = String(res.proposal?.id || "");
      const fallback = res.used_model ? "（模型整理）" : res.model_error ? "（模型回退：规则整理）" : "（规则整理）";
      core.setNotice("已生成记忆手册候选 " + proposalId.slice(0, 8) + fallback + "，可在「进化中心」审批");
      await loadKnowledge();
    } catch (err) {
      core.setNotice("整理记忆失败: " + String(err));
    } finally {
      core.knowledgeBusy.set(false);
    }
  };

  const knowledgeFromExperience = async (id: string): Promise<void> => {
    try {
      const p = core.project();
      const res = await api("/knowledge/from_experience", {
        experience_id: id,
        project_id: p ? p.id : null,
      });
      core.setNotice(
        "已生成知识候选 " + String(res.proposal?.id || "").slice(0, 8) + "，可在「进化中心」审批",
      );
    } catch (err) {
      core.setNotice("生成知识候选失败: " + String(err));
    }
  };


  return {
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
