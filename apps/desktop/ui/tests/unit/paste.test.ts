import { describe, expect, test } from "nsh/test";
import { MAX_ATTACHMENT_BYTES, buildTextPreview, isLargePastedText } from "../../src/state/attachments";

describe("paste attachment helpers", () => {
  test("MAX_ATTACHMENT_BYTES is 4 MiB", () => {
    expect(MAX_ATTACHMENT_BYTES).toBe(4 * 1024 * 1024);
  });

  test("isLargePastedText triggers at 800 chars or more than 12 lines", () => {
    expect(isLargePastedText("a".repeat(799))).toBe(false);
    expect(isLargePastedText("a".repeat(800))).toBe(true);
    expect(isLargePastedText(Array.from({ length: 12 }, () => "line").join("\n"))).toBe(false);
    expect(isLargePastedText(Array.from({ length: 13 }, () => "line").join("\n"))).toBe(true);
    expect(isLargePastedText("")).toBe(false);
  });

  test("buildTextPreview keeps two lines, each capped at 80 chars", () => {
    expect(buildTextPreview("one\ntwo\nthree")).toBe("one\ntwo");
    expect(buildTextPreview("short")).toBe("short");
    expect(buildTextPreview("x".repeat(81) + "\n" + "y".repeat(80))).toBe("x".repeat(80) + "…\n" + "y".repeat(80));
    expect(buildTextPreview("")).toBe("");
  });
});
