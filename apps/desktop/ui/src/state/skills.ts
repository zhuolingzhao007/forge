import { signal } from "nsh";
import { api } from "../api";
import type { SkillInfo, SkillInput } from "../types";
import type { StoreCore } from "./core";

/** Skills management state: built-in skills merged with the data-dir overlay. */
export function createSkills(core: StoreCore) {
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
      const list = (res.skills || []) as SkillInfo[];
      skills.set(list);
      const current = skillsSelectedId();
      if (!current || !list.some((skill) => skill.id === current)) {
        skillsSelectedId.set(list.length > 0 ? list[0].id : null);
      }
    } catch (err) {
      core.setNotice("读取技能失败: " + String(err));
    } finally {
      skillsBusy.set(false);
    }
  };

  const saveSkill = async (input: SkillInput): Promise<boolean> => {
    if (skillsBusy()) return false;
    skillsBusy.set(true);
    try {
      await api("/skills/save", input);
      skillsBusy.set(false);
      await loadSkills();
      core.setNotice(`已保存技能 ${input.id}`);
      return true;
    } catch (err) {
      core.setNotice("保存技能失败: " + String(err));
      return false;
    } finally {
      skillsBusy.set(false);
    }
  };

  const deleteSkill = async (id: string): Promise<boolean> => {
    if (skillsBusy()) return false;
    skillsBusy.set(true);
    try {
      const res = await api("/skills/delete", { id });
      skillsBusy.set(false);
      await loadSkills();
      core.setNotice(res.restoredBuiltin ? `已删除覆盖，恢复内置技能 ${id}` : `已删除技能 ${id}`);
      return true;
    } catch (err) {
      core.setNotice("删除技能失败: " + String(err));
      return false;
    } finally {
      skillsBusy.set(false);
    }
  };

  return { skills, skillsBusy, skillsSelectedId, selectSkill, loadSkills, saveSkill, deleteSkill };
}

export type SkillsState = ReturnType<typeof createSkills>;
