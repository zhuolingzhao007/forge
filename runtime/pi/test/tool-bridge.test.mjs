import assert from "node:assert/strict";
import test from "node:test";
import { bridgeTool } from "../dist/tool-bridge.js";
import { mergeCustomToolSchemas } from "../dist/tool-schemas.js";

const schemas = mergeCustomToolSchemas([]);

test("tool bridge routes each request to its current session and invocation", async () => {
  const requests = [];
  const record = { id: "session-a", invocationId: "turn-1" };
  const tool = bridgeTool(record, {
    async request(method, params) {
      requests.push({ method, params });
      return { success: true, content: [{ type: "text", text: "source" }] };
    },
  }, "read_file", schemas);

  await tool.execute("call-1", { path: "src/a.ts" });
  record.invocationId = "turn-2";
  await tool.execute("call-2", { path: "src/b.ts" });
  assert.deepEqual(requests, [
    { method: "tool.execute", params: { sessionId: "session-a", invocationId: "turn-1", toolCallId: "call-1", name: "read_file", arguments: { path: "src/a.ts" } } },
    { method: "tool.execute", params: { sessionId: "session-a", invocationId: "turn-2", toolCallId: "call-2", name: "read_file", arguments: { path: "src/b.ts" } } },
  ]);
  record.invocationId = undefined;
  await assert.rejects(tool.execute("call-3", {}), /no active invocation/);
  assert.equal(requests.length, 2);
});

test("tool bridge preserves text, images and metadata across the Rust boundary", async () => {
  const metadata = { sha256: "file-digest", truncated: true, nextOffset: 501 };
  const tool = bridgeTool({ id: "s", invocationId: "i" }, {
    request: async () => ({
      success: true,
      content: [{ type: "text", text: "first" }, { type: "image", data: "aW1hZ2U=", mimeType: "image/png" }, { type: "text", text: "second" }],
      metadata,
    }),
  }, "read_file", schemas);
  const result = await tool.execute("c", { path: "src/a.ts" });
  assert.deepEqual(result.details, metadata);
  assert.deepEqual(result.content[0], { type: "image", data: "aW1hZ2U=", mimeType: "image/png" });
  assert.ok(result.content[1].text.startsWith("first\nsecond"));
  assert.ok(result.content[1].text.includes('"sha256":"file-digest"'));
  assert.ok(result.content[1].text.includes('"nextOffset":501'));
});

test("tool bridge propagates policy rejection as a failure", async () => {
  const tool = bridgeTool({ id: "s", invocationId: "i" }, {
    request: async () => ({ success: false, error: { code: "OUT_OF_SCOPE", message: "outside write scope" } }),
  }, "write_file", schemas);
  await assert.rejects(tool.execute("c", {}), /OUT_OF_SCOPE: outside write scope/);
});
