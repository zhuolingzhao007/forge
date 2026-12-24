import { describe, expect, test } from "nsh/test";
import {
  addedLineNumbers,
  diffHunkCount,
  diffLineClass,
  diffStats,
  isDiffUsable,
  isNewFileDiff,
  parseDiffLines,
} from "../../src/lib/diff";

const SAMPLE = [
  "diff --git a/src/a.ts b/src/a.ts",
  "index 1111111..2222222 100644",
  "--- a/src/a.ts",
  "+++ b/src/a.ts",
  "@@ -1,3 +1,3 @@",
  " const a = 1;",
  "-const b = 2;",
  "+const b = 3;",
  " const c = 4;",
  "@@ -10,2 +10,3 @@",
  " const d = 5;",
  "+const e = 6;",
  " const f = 7;",
].join("\n");

describe("diff helpers", () => {
  test("parseDiffLines drops file headers and classifies hunk/add/del/context lines", () => {
    const lines = parseDiffLines(SAMPLE);
    expect(lines.some((l) => l.text.startsWith("---") || l.text.startsWith("+++") || l.text.startsWith("diff --git") || l.text.startsWith("index "))).toBe(false);
    expect(lines.find((l) => l.kind === "hunk")?.text).toBe("@@ -1,3 +1,3 @@");
    expect(lines.filter((l) => l.kind === "add").map((l) => l.text)).toEqual(["+const b = 3;", "+const e = 6;"]);
    expect(lines.filter((l) => l.kind === "del").map((l) => l.text)).toEqual(["-const b = 2;"]);
    expect(lines.filter((l) => l.kind === "ctx")).toHaveLength(4);
  });

  test("diffLineClass maps kinds to theme classes", () => {
    expect(diffLineClass("add")).toBe("text-success");
    expect(diffLineClass("del")).toBe("text-danger");
    expect(diffLineClass("hunk")).toBe("text-accent");
    expect(diffLineClass("ctx")).toBe("text-muted-foreground");
  });

  test("diffHunkCount counts @@ headers", () => {
    expect(diffHunkCount(SAMPLE)).toBe(2);
    expect(diffHunkCount("no hunks here")).toBe(0);
  });

  test("diffStats counts added and deleted lines", () => {
    expect(diffStats(SAMPLE)).toEqual({ additions: 2, deletions: 1 });
    expect(diffStats("")).toEqual({ additions: 0, deletions: 0 });
  });

  test("isNewFileDiff detects creation from an empty file only", () => {
    expect(isNewFileDiff("@@ -0,0 +1,12 @@\n+hello")).toBe(true);
    expect(isNewFileDiff("@@ -1,1 +1,1 @@\n-a\n+b")).toBe(false);
    expect(isNewFileDiff("")).toBe(false);
  });

  test("addedLineNumbers follows new-file numbering across hunks and deletions", () => {
    // First hunk starts at new line 1: line 1 ctx, line 2 added (+const b = 3;), line 3 ctx.
    // Second hunk starts at new line 10: line 10 ctx, line 11 added (+const e = 6;), line 12 ctx.
    expect(addedLineNumbers(SAMPLE)).toEqual([2, 11]);
  });

  test("addedLineNumbers handles no-newline markers without advancing the counter", () => {
    const diff = ["@@ -1,2 +1,2 @@", " ctx", "+added", "\\ No newline at end of file", "+after"].join("\n");
    expect(addedLineNumbers(diff)).toEqual([2, 3]);
  });

  test("isDiffUsable rejects truncated, empty and malformed diffs", () => {
    expect(isDiffUsable(SAMPLE)).toBe(true);
    expect(isDiffUsable(SAMPLE, true)).toBe(false);
    expect(isDiffUsable("")).toBe(false);
    expect(isDiffUsable("   ")).toBe(false);
    expect(isDiffUsable("@@ -1 +1 @@\n+ok\n…(truncated)")).toBe(false);
    expect(isDiffUsable("plain text without a hunk")).toBe(false);
  });
});
