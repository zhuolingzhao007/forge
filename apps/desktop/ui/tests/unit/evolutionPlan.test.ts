import { describe, expect, test } from "nsh/test";
import {
  DEFAULT_OVERRIDE_REASON,
  experienceStatusLabel,
  proposalActionState,
  promotionImpact,
  summarizeSkipReasons,
} from "../../src/lib/evolutionPlan";

describe("evolution presentation plan helpers", () => {
  test("proposalActionState maps statuses to honest actions", () => {
    expect(proposalActionState("promoted", true).mode).toBe("none");
    expect(proposalActionState("rejected", true).mode).toBe("none");
    expect(proposalActionState("rolled_back", true).mode).toBe("none");
    expect(proposalActionState("eligible", true).mode).toBe("direct");
    expect(proposalActionState("eligible", false).mode).toBe("review");
    expect(proposalActionState("candidate", false).label).toBe("审阅后采纳");
    expect(proposalActionState("inconclusive", true).label).toContain("实验无定论");
  });

  test("promotionImpact reports real consumers for all wired targets", () => {
    expect(promotionImpact({ target_kind: "knowledge" }).live).toBe(true);
    expect(promotionImpact({ target_kind: "skill" }).where).toContain("phases");
    const ctx = promotionImpact({ target_kind: "context_policy", proposed_change: { config: { max_total_tokens: 4500 } } });
    expect(ctx.detail).toContain("4500");
    expect(ctx.detail).toContain("不放宽审批");
    expect(promotionImpact({ target_kind: "tool" }).live).toBe(true);
    expect(promotionImpact({ target_kind: "tool" }).where).toContain("ToolGateway");
    expect(DEFAULT_OVERRIDE_REASON).toContain("未做对照实验");
  });

  test("summarizeSkipReasons groups cooldown, active and threshold skips", () => {
    const text = summarizeSkipReasons({
      skip_reasons: [
        { kind: "a", reason: "cooldown" },
        { kind: "b", reason: "cooldown" },
        { kind: "c", reason: "active_proposal" },
        { kind: "d", reason: "below_threshold" },
      ],
    });
    expect(text).toContain("冷却期/无新观测 2 类");
    expect(text).toContain("已有活跃提案 1 类");
    expect(text).toContain("观测未达阈值 1 类");
    expect(summarizeSkipReasons({})).toBe("");
  });

  test("experienceStatusLabel translates lifecycle states", () => {
    expect(experienceStatusLabel("active")).toBe("已启用注入");
    expect(experienceStatusLabel("deprecated")).toBe("已停用注入");
    expect(experienceStatusLabel(null)).toBe("");
  });
});
