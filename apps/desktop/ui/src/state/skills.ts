import { signal } from "nsh";
import { t } from "../i18n";
import { api } from "../api";
import type { SkillInfo, SkillInput } from "../types";
import type { StoreCore } from "./core";

/** Skills management state: built-in skills merged with the data-dir overlay. */
export function createSkills(core: Pick<StoreCore, "setNotice">) {
  const skills = signal<SkillInfo[]>([]);
  const skillsBusy = signal(false);
  const skillsSelectedId = signal<string | null>(null);

  const selectSkill = (id: string | null) => {
    skillsSelectedId.set(id);
  };

  const loadSkills = async (): Promise<void> => {
    skillsBusy.set(true);
    try {
      const res = await api("/skills");
      const list = res.skills || [];
      skills.set(list);
      const current = skillsSelectedId();
      if (!current || !list.some((skill) => skill.id === current)) {
        skillsSelectedId.set(list.length > 0 ? list[0].id : null);
      }
    } catch (err) {
      core.setNotice(t("error.loadSkillsFailed") + String(err));
    } finally {
      skillsBusy.set(false);
    }
  };

  const saveSkill = async (input: SkillInput): Promise<{ ok: boolean; error?: string }> => {
    if (skillsBusy()) return { ok: false, error: t("skills.savingWait") };
    skillsBusy.set(true);
    try {
      await api("/skills/save", input);
      skillsBusy.set(false);
      await loadSkills();
      skillsSelectedId.set(input.id.trim());
      core.setNotice(t("skills.savedMessage", { id: input.id }));
      return { ok: true };
    } catch (err) {
      return { ok: false, error: String(err) };
    } finally {
      skillsBusy.set(false);
    }
  };

  const deleteSkill = async (id: string): Promise<{ ok: boolean; error?: string }> => {
    if (skillsBusy()) return { ok: false, error: t("skills.processingOperation") };
    skillsBusy.set(true);
    try {
      const res = await api("/skills/delete", { id });
      skillsBusy.set(false);
      await loadSkills();
      core.setNotice(res.restoredBuiltin ? t("skills.overrideRemovedMessage", { id }) : t("skills.deletedSkillNotice", { id }));
      return { ok: true };
    } catch (err) {
      return { ok: false, error: String(err) };
    } finally {
      skillsBusy.set(false);
    }
  };

  return { skills, skillsBusy, skillsSelectedId, selectSkill, loadSkills, saveSkill, deleteSkill };
}

export type SkillsState = ReturnType<typeof createSkills>;
