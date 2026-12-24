import { describe, expect, test } from "nsh/test";
import {
  formatMs,
  insightAreaLabel,
  insightPriorityLabel,
  insightPriorityTone,
  kindLabel,
  statusLabel,
  statusTone,
  targetLabel,
  truncateText,
  verdictLabel,
  verdictTone,
} from "../../src/components/evolution/labels";

describe("evolution labels", () => {
  test("maps known observation kinds, target kinds and statuses to Chinese labels", () => {
    expect(kindLabel("repeated_file_read")).toBe("重复读取文件");
    expect(kindLabel("successful_strategy")).toBe("成功策略");
    expect(kindLabel("user_rejected_change")).toBe("用户拒绝变更");
    expect(targetLabel("context_policy")).toBe("上下文策略");
    expect(targetLabel("skill")).toBe("技能");
    expect(statusLabel("awaiting_approval")).toBe("待审批");
    expect(statusLabel("proposed")).toBe("待验证");
    expect(statusLabel("inconclusive")).toBe("结论不明");
  });

  test("unknown values fall back to the raw string", () => {
    expect(kindLabel("brand_new_kind")).toBe("brand_new_kind");
    expect(targetLabel("unknown_target")).toBe("unknown_target");
    expect(statusLabel("weird_status")).toBe("weird_status");
    expect(verdictLabel("whatever")).toBe("whatever");
  });

  test("statusTone groups positive, negative and pending statuses", () => {
    for (const s of ["promoted", "evaluated", "accepted", "eligible"]) expect(statusTone(s)).toBe("success");
    for (const s of ["rejected", "inconclusive"]) expect(statusTone(s)).toBe("danger");
    for (const s of ["awaiting_approval", "candidate", "proposed", "experimenting"]) expect(statusTone(s)).toBe("accent");
    for (const s of ["open", "planned", "running"]) expect(statusTone(s)).toBe("default");
  });

  test("verdict labels and tones follow the effect direction", () => {
    expect(verdictLabel("improved")).toBe("改善");
    expect(verdictLabel("regressed")).toBe("变差");
    expect(verdictLabel("neutral")).toBe("持平");
    expect(verdictLabel("no_data")).toBe("暂无数据");
    expect(verdictTone("improved")).toBe("success");
    expect(verdictTone("regressed")).toBe("danger");
    expect(verdictTone("neutral")).toBe("default");
    expect(verdictTone("no_data")).toBe("default");
  });

  test("formatMs picks ms, seconds and minutes and tolerates empty values", () => {
    expect(formatMs(0)).toBe("0 ms");
    expect(formatMs(-5)).toBe("0 ms");
    expect(formatMs(750)).toBe("750 ms");
    expect(formatMs(1000)).toBe("1.0 秒");
    expect(formatMs(1500)).toBe("1.5 秒");
    expect(formatMs(59_999)).toBe("60.0 秒");
    expect(formatMs(60_000)).toBe("1.0 分钟");
    expect(formatMs(150_000)).toBe("2.5 分钟");
  });

  test("truncateText only cuts strings longer than the limit", () => {
    expect(truncateText("short", 10)).toBe("short");
    expect(truncateText("exactlyten", 10)).toBe("exactlyten");
    expect(truncateText("elevenchars", 10)).toBe("elevenchar…");
  });

  test("insight area and priority labels map to Chinese and tones", () => {
    expect(insightAreaLabel("performance")).toBe("性能");
    expect(insightAreaLabel("workflow")).toBe("流程");
    expect(insightAreaLabel("unknown-area")).toBe("unknown-area");
    expect(insightPriorityLabel("high")).toBe("高优先");
    expect(insightPriorityLabel("low")).toBe("低优先");
    expect(insightPriorityTone("high")).toBe("danger");
    expect(insightPriorityTone("medium")).toBe("warning");
    expect(insightPriorityTone("low")).toBe("default");
  });
});
