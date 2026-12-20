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
