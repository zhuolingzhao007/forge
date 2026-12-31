import { t } from "../../src/i18n";
import { describe, expect, test } from "nsh/test";
import {
  APPROVAL_POLICY_OPTIONS,
  THINKING_LEVELS,
  THINKING_LEVEL_OPTIONS,
  VERIFY_LEVELS,
} from "../../src/lib/options";

describe("option lists", () => {
  test("verify levels expose L1..L5", () => {
    expect(VERIFY_LEVELS.map((v) => v.value)).toEqual(["L1", "L2", "L3", "L4", "L5"]);
  });

  test("thinking levels cover off..xhigh with matching select options", () => {
    expect(THINKING_LEVELS.map((t) => t.value)).toEqual(["off", "minimal", "low", "medium", "high", "xhigh"]);
    expect(THINKING_LEVEL_OPTIONS).toHaveLength(THINKING_LEVELS.length);
    const medium = THINKING_LEVEL_OPTIONS.find((o) => o.value === "medium");
    expect(medium ? t(medium.title) : "").toBe("中（默认 · medium）");
  });

  test("approval policies offer allow, ask and readonly", () => {
    expect(APPROVAL_POLICY_OPTIONS.map((o) => o.value)).toEqual(["allow", "ask", "readonly"]);
    expect(APPROVAL_POLICY_OPTIONS.every((o) => o.label.length > 0 && o.description.length > 0)).toBe(true);
  });
});
