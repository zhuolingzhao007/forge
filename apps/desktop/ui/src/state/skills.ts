import { signal } from "nsh";
import { api } from "../api";
import type { SkillInfo, SkillInput } from "../types";
import type { StoreCore } from "./core";

/** Skills management state: built-in skills merged with the data-dir overlay. */
export function createSkills(core: StoreCore) {
  const skills = signal<SkillInfo[]>([]);
  const skillsBusy = signal(false);

  const loadSkills = async (): Promise<void> => {
    skillsBusy.set(true);
    try {
      const res = await api("/skills");
      skills.set((res.skills || []) as SkillInfo[]);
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

  return { skills, skillsBusy, loadSkills, saveSkill, deleteSkill };
}

export type SkillsState = ReturnType<typeof createSkills>;
