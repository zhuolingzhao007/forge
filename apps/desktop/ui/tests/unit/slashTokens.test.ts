import { describe, expect, test } from "nsh/test";
import { draftHighlightSegments } from "../../src/components/Composer";

describe("draftHighlightSegments", () => {
  test("highlights a leading slash token", () => {
    expect(draftHighlightSegments("/compact")).toEqual([{ text: "/compact", highlight: true }]);
  });

  test("highlights tokens after whitespace and keeps surrounding text", () => {
    expect(draftHighlightSegments("hello /compact and /review-changes test")).toEqual([
      { text: "hello ", highlight: false },
      { text: "/compact", highlight: true },
      { text: " and ", highlight: false },
      { text: "/review-changes", highlight: true },
      { text: " test", highlight: false },
    ]);
  });

  test("does not highlight slashes inside words", () => {
    expect(draftHighlightSegments("foo/bar")).toEqual([{ text: "foo/bar", highlight: false }]);
    expect(draftHighlightSegments("a /b/c d")).toEqual([
      { text: "a ", highlight: false },
      { text: "/b", highlight: true },
      { text: "/c d", highlight: false },
    ]);
  });

  test("supports newlines as separators and stops at invalid characters", () => {
    expect(draftHighlightSegments("line\n/compact")).toEqual([
      { text: "line\n", highlight: false },
      { text: "/compact", highlight: true },
    ]);
    expect(draftHighlightSegments("/com pact")).toEqual([
      { text: "/com", highlight: true },
      { text: " pact", highlight: false },
    ]);
  });

  test("returns a single unhighlighted segment for empty or plain text", () => {
    expect(draftHighlightSegments("")).toEqual([{ text: "", highlight: false }]);
    expect(draftHighlightSegments("plain text")).toEqual([{ text: "plain text", highlight: false }]);
  });
});
