import { describe, expect, test } from "nsh/test";
import {
  AGENT_OPTIONS,
  APPROVAL_POLICY_OPTIONS,
  TEAM_VERIFY_OPTIONS,
  THINKING_LEVELS,
  THINKING_LEVEL_OPTIONS,
  VERIFY_LEVELS,
} from "../../src/lib/options";

describe("option lists", () => {
  test("agent options are the allowed team sizes", () => {
    expect(AGENT_OPTIONS.map((o) => o.value)).toEqual(["1", "2", "3", "4", "6", "8"]);
    expect(AGENT_OPTIONS.every((o) => o.title.endsWith("个 Agent"))).toBe(true);
  });

  test("verify levels expose L1..L5 and team verify prepends the none option", () => {
    expect(VERIFY_LEVELS.map((v) => v.value)).toEqual(["L1", "L2", "L3", "L4", "L5"]);
    expect(TEAM_VERIFY_OPTIONS.map((o) => o.value)).toEqual(["none", "L1", "L2", "L3", "L4", "L5"]);
    expect(TEAM_VERIFY_OPTIONS[0]).toEqual({ value: "none", title: "不自动验证" });
  });

  test("thinking levels cover off..xhigh with matching select options", () => {
    expect(THINKING_LEVELS.map((t) => t.value)).toEqual(["off", "minimal", "low", "medium", "high", "xhigh"]);
    expect(THINKING_LEVEL_OPTIONS).toHaveLength(THINKING_LEVELS.length);
    expect(THINKING_LEVEL_OPTIONS.find((o) => o.value === "medium")?.title).toBe("中（默认 · medium）");
  });

  test("approval policies offer allow, ask and readonly", () => {
    expect(APPROVAL_POLICY_OPTIONS.map((o) => o.value)).toEqual(["allow", "ask", "readonly"]);
    expect(APPROVAL_POLICY_OPTIONS.every((o) => o.label.length > 0 && o.description.length > 0)).toBe(true);
  });
});
