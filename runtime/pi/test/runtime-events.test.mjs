import assert from "node:assert/strict";
import test from "node:test";
import { PiRuntimeAdapter } from "../dist/runtime.js";

function adapterWithEvents() {
  const events = [];
  const runtime = new PiRuntimeAdapter({
    notify(method, params) {
      events.push({ method, params });
    },
    request: async () => ({}),
  });
  return { runtime, events };
}

test("forwards thinking deltas as agent.thinkingDelta alongside text deltas", () => {
  const { runtime, events } = adapterWithEvents();
  const record = {
    id: "s1",
    invocationId: "inv-1",
    sequence: 0,
    watchdog: { touch() {} },
  };
  runtime.onSessionEvent(record, {
    type: "message_update",
    assistantMessageEvent: { type: "thinking_delta", delta: "考虑" },
  });
  runtime.onSessionEvent(record, {
    type: "message_update",
    assistantMessageEvent: { type: "text_delta", delta: "答案" },
  });
  assert.equal(events.length, 2);
  assert.deepEqual(events[0], {
    method: "agent.thinkingDelta",
    params: { sessionId: "s1", invocationId: "inv-1", sequence: 0, text: "考虑" },
  });
  assert.deepEqual(events[1], {
    method: "agent.textDelta",
    params: { sessionId: "s1", invocationId: "inv-1", sequence: 1, text: "答案" },
  });
});

test("forwards compaction and retry events with context usage", () => {
  const { runtime, events } = adapterWithEvents();
  const record = {
    id: "s1",
    invocationId: "inv-1",
    sequence: 0,
    watchdog: { touch() {} },
    session: { getContextUsage: () => ({ tokens: 1200, contextWindow: 10000, percent: 12 }) },
  };
  runtime.onSessionEvent(record, { type: "compaction_start", reason: "threshold" });
  runtime.onSessionEvent(record, {
    type: "compaction_end",
    reason: "threshold",
    result: { summary: "summary text", firstKeptEntryId: "e1", tokensBefore: 9000 },
    aborted: false,
    willRetry: false,
  });
  runtime.onSessionEvent(record, {
    type: "auto_retry_start",
    attempt: 1,
    maxAttempts: 3,
    delayMs: 2000,
    errorMessage: "rate limited",
  });
  runtime.onSessionEvent(record, { type: "auto_retry_end", success: true, attempt: 1 });

  assert.equal(events[0].method, "agent.compactionStart");
  assert.equal(events[0].params.reason, "threshold");
  assert.equal(events[1].method, "agent.compactionEnd");
  assert.equal(events[1].params.result.tokensBefore, 9000);
  assert.deepEqual(events[1].params.contextUsage, { tokens: 1200, contextWindow: 10000, percent: 12 });
  assert.equal(events[2].method, "agent.retryStart");
  assert.equal(events[2].params.attempt, 1);
  assert.equal(events[2].params.errorMessage, "rate limited");
  assert.equal(events[3].method, "agent.retryEnd");
  assert.equal(events[3].params.success, true);
});
