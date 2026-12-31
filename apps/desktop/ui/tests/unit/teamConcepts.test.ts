import { t } from "../../src/i18n";
import { describe, expect, test } from "nsh/test";
import { VERIFY_LEVELS } from "../../src/lib/options";
import {
  AUTONOMY_GUIDE,
  CONFIRM_MODE_GUIDE,
  PIPELINE_GUIDE,
  autonomyGuide,
  autonomyShortLabel,
  pipelineGuide,
} from "../../src/lib/teamConcepts";
import { MISSION_CONFIRM_MODE_OPTIONS } from "../../src/lib/settings";
import { autonomyForMode } from "../../src/lib/timeline";
import { gateNameLabel } from "../../src/ui/format";
import { GATE_FLOW_NOTE, REDTEAM_GATE_NOTE, TASK_VERIFY_NOTE_SHORT } from "../../src/lib/teamConcepts";

describe("team concept guides match kernel semantics", () => {
  test("five pipeline templates match forge-mission stage sequences", () => {
    expect(PIPELINE_GUIDE.map((p) => p.id)).toEqual(["quick", "standard", "full", "bugfix", "refactor"]);
    expect(pipelineGuide("quick").flow).toBe("计划 → 执行 → 交付");
    expect(pipelineGuide("standard").flow).toBe("计划 → 执行 → 验证 → 交付");
    expect(pipelineGuide("full").flow).toBe("需求 → 计划 → 执行 → 验证 → 交付 → 复盘");
    expect(pipelineGuide("bugfix").flow).toBe("复现 → 计划 → 执行 → 验证");
    expect(pipelineGuide("refactor").flow).toBe("基线 → 计划 → 执行 → 验证");
    expect(PIPELINE_GUIDE.every((p) => p.summary.length > 0 && p.bestFor.length > 0)).toBe(true);
    expect(pipelineGuide("unknown").id).toBe("standard");
  });

  test("confirm modes derive matching autonomy levels with autonomyForMode", () => {
    expect(CONFIRM_MODE_GUIDE.map((c) => c.value)).toEqual(["key", "auto", "strict"]);
    for (const c of CONFIRM_MODE_GUIDE) {
      expect(c.autoLevel).toBe(autonomyForMode(c.value));
    }
    const settingsOpts = MISSION_CONFIRM_MODE_OPTIONS.map((o) => o.value);
    expect(settingsOpts).toEqual(["key", "auto", "strict"]);
    expect(t(MISSION_CONFIRM_MODE_OPTIONS[0].description)).toBe(t(CONFIRM_MODE_GUIDE[0].desc));
  });

  test("autonomy guide covers L0..L4 and formats non-ambiguous chip label", () => {
    expect(AUTONOMY_GUIDE.map((a) => a.level)).toEqual([0, 1, 2, 3, 4]);
    expect(autonomyShortLabel(1)).toBe("自治 L1");
    expect(autonomyShortLabel(3)).toBe("自治 L3");
    expect(autonomyGuide(3).title).toContain("L3");
    expect(autonomyGuide(2).summary).toContain("最严格");
    expect(autonomyGuide(2).summary).not.toContain("默认映射为「全自动」");
    const autoItem = CONFIRM_MODE_GUIDE.find((c) => c.value === "auto");
    expect(autoItem ? t(autoItem.desc) : "").toContain("自动通过所有人工门禁");
  });

  test("verification notes accurately describe pre-merge engine checks and redteam handling", () => {
    expect(t(TASK_VERIFY_NOTE_SHORT)).toContain("合并前");
    expect(t(TASK_VERIFY_NOTE_SHORT)).toContain("拒绝合并");
    expect(t(TASK_VERIFY_NOTE_SHORT)).not.toContain("不会自动跑测试");
    expect(t(GATE_FLOW_NOTE)).toContain("合并前验证");
    expect(t(REDTEAM_GATE_NOTE)).toContain("uncertain");
    expect(t(REDTEAM_GATE_NOTE)).toContain("绝不静默放行");
    expect(gateNameLabel("redteam")).toBe("红队评审");
  });

  test("verify levels describe engine capabilities accurately", () => {
    expect(VERIFY_LEVELS.map((l) => l.value)).toEqual(["L1", "L2", "L3", "L4", "L5"]);
    expect(VERIFY_LEVELS[0].cap).toContain("type-check");
    expect(VERIFY_LEVELS[0].cap).not.toContain("test");
    expect(VERIFY_LEVELS[1].cap).toContain("test");
    expect(VERIFY_LEVELS[1].cap).toBe(VERIFY_LEVELS[2].cap);
    expect(VERIFY_LEVELS[3].cap).toContain("model-check");
    expect(VERIFY_LEVELS[3].cap).toBe(VERIFY_LEVELS[4].cap);
    expect(VERIFY_LEVELS.every((l) => l.desc.length > 10 && l.shortTitle.length > 0)).toBe(true);
  });
});
