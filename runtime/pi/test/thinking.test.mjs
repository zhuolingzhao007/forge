import assert from "node:assert/strict";
import test from "node:test";
import { PiRuntimeAdapter } from "../dist/runtime.js";
import { parseThinkingLevel, THINKING_LEVELS } from "../dist/thinking.js";

test("parses every Pi thinking level and treats empty input as default", () => {
  for (const level of THINKING_LEVELS) {
    assert.equal(parseThinkingLevel(level), level);
  }
  assert.equal(parseThinkingLevel(undefined), undefined);
  assert.equal(parseThinkingLevel(null), undefined);
  assert.equal(parseThinkingLevel(""), undefined);
});

test("rejects unknown thinking levels", () => {
  assert.throws(() => parseThinkingLevel("max"), /invalid thinkingLevel/);
  assert.throws(() => parseThinkingLevel("MEDIUM"), /invalid thinkingLevel/);
  assert.throws(() => parseThinkingLevel(3), /invalid thinkingLevel/);
});

test("session.create rejects an invalid thinking level with JSON-RPC -32602", async () => {
  const runtime = new PiRuntimeAdapter({ notify() {}, request: async () => ({}) });
  await assert.rejects(
    runtime.handle("session.create", {
      sessionId: "s", workspaceId: "w", cwd: "/tmp", systemPrompt: "p", tools: [], thinkingLevel: "max",
    }),
    (err) => {
      assert.equal(err.code, -32602);
      assert.match(err.message, /invalid thinkingLevel: max/);
      return true;
    },
  );
});
