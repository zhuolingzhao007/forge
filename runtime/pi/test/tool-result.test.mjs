import assert from "node:assert/strict";
import test from "node:test";
import { formatToolResultContent } from "../dist/tool-result.js";

test("appends non-empty metadata so the model can read hashes and counts", () => {
  const out = formatToolResultContent("hello", { sha256: "abc123", hashAlgorithm: "blake3" });
  assert.equal(out, 'hello\n\n[metadata] {"sha256":"abc123","hashAlgorithm":"blake3"}');
});

test("leaves text untouched when metadata is empty or not an object", () => {
  assert.equal(formatToolResultContent("hello", {}), "hello");
  assert.equal(formatToolResultContent("hello", null), "hello");
  assert.equal(formatToolResultContent("hello", ["x"]), "hello");
  assert.equal(formatToolResultContent("hello", "raw"), "hello");
});

test("strips bulky UI-only diff/stdout/stderr fields from model metadata", () => {
  const out = formatToolResultContent("edited a.rs", {
    path: "a.rs",
    sha256: "deadbeef",
    diff: "--- a\n+++ b\n+huge diff...",
    stdout: "duplicated stdout",
    stderr: "duplicated stderr",
  });
  assert.equal(out, 'edited a.rs\n\n[metadata] {"path":"a.rs","sha256":"deadbeef"}');
  assert.equal(formatToolResultContent("only diff", { diff: "--- a" }), "only diff");
});
