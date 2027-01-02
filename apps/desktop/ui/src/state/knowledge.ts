import { signal } from "nsh";
import { t } from "../i18n";
import { api as desktopApi } from "../api";
import type { ContextManifest, MemoryInstruction, MemoryPlaybook } from "../types";
import type { StoreCommands, StoreCore } from "./core";

type KnowledgeContext = Pick<StoreCore, "project" | "setNotice"> & {
  commands: Pick<StoreCommands, "knowledgeItems" | "experiences" | "knowledgeBusy">;
};

/** Memory Center slice: project knowledge, experiences, playbook and curation. */
export function createKnowledge(core: KnowledgeContext, api = desktopApi) {
  const commands = core.commands;
  const knowledgeInstructions = signal<MemoryInstruction[]>([]);
  const knowledgeManifest = signal<ContextManifest | null>(null);
  const memoryPlaybook = signal<MemoryPlaybook | null>(null);
  let selection = 0;
  let readSequence = 0;

  const resetKnowledge = () => {
    selection += 1;
    readSequence += 1;
    commands.knowledgeItems.set([]);
    commands.experiences.set([]);
    commands.knowledgeBusy.set(false);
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
      commands.knowledgeItems.set(data.items || []);
      commands.experiences.set(data.experiences || []);
      knowledgeInstructions.set(data.instructions || []);
      knowledgeManifest.set(data.lastManifest || null);
      memoryPlaybook.set(data.playbook || null);
    } catch (err) {
      if (current()) core.setNotice(t("error.loadMemoryFailed") + String(err));
    }
  };

  // A completed write belongs to its original selection, including across A → B → A.
  const mutate = async (action: () => Promise<string>, failure: string, busy = false) => {
    const version = selection;
    if (busy) commands.knowledgeBusy.set(true);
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
      if (busy && version === selection) commands.knowledgeBusy.set(false);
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
      core.setNotice(t("error.titleContentRequired"));
      return false;
    }
    const project_id = scope === "project" ? core.project()?.id ?? null : null;
    const fields = { project_id, kind, title, content };
    return mutate(async () => {
      if (id === null) await api("/knowledge_add", fields);
      else await api("/knowledge_update", { id, ...fields });
      return id === null ? t("knowledge.saved") : t("knowledge.updated");
    }, id === null ? t("knowledge.saveFailed") : t("knowledge.updateFailed"), true);
  };

  const addKnowledge = (kind: string, title: string, content: string, scope: "project" | "global" = "project") =>
    saveKnowledge(null, kind, title, content, scope);

  const updateKnowledge = (id: string, kind: string, title: string, content: string, scope: "project" | "global") =>
    saveKnowledge(id, kind, title, content, scope);

  const deleteKnowledge = async (id: string): Promise<void> => {
    await mutate(async () => {
      await api("/knowledge_delete", { id });
      return t("status.knowledgeDeleted");
    }, t("error.knowledgeDeleteFailed"));
  };

  const toggleKnowledge = async (id: string, enabled: boolean): Promise<void> => {
    await mutate(async () => {
      await api("/knowledge_toggle", { id, enabled });
      return enabled ? t("status.knowledgeEnabled") : t("knowledge.disabled");
    }, t("knowledge.toggleFailed"));
  };

  const setExperienceStatus = async (id: string, status: "active" | "deprecated"): Promise<void> => {
    await mutate(async () => {
      await api("/experience_status", { id, status });
      return status === "active" ? t("knowledge.experienceEnabled") : t("status.experienceDisabled");
    }, t("error.toggleExperienceFailed"));
  };

  const curateMemory = async (): Promise<void> => {
    const p = core.project();
    if (!p) {
      core.setNotice(t("knowledge.selectProjectFirst"));
      return;
    }
    await mutate(async () => {
      const res = await api("/memory/curate", {
        project_id: p.id,
        use_model: true,
      });
      const proposalId = String(res.proposal?.id || "");
      const fallback = res.used_model ? t("evolution.modelOrganized") : res.model_error ? t("knowledge.ruleFallbackBadge") : t("evolution.ruleOrganized");
      return t("knowledge.playbookCandidateGenerated") + proposalId.slice(0, 8) + fallback + t("evolution.reviewInCenter");
    }, t("knowledge.organizeFailed"), true);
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
        t("evolution.knowledgeCandidateGenerated") + String(res.proposal?.id || "").slice(0, 8) + t("evolution.reviewInCenter"),
      );
    } catch (err) {
      if (version === selection) core.setNotice(t("knowledge.generateCandidateFailed") + String(err));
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
