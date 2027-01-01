import assert from "node:assert/strict";
import test from "node:test";
import { CONTEXT_TOOL_SCHEMAS } from "../dist/context-tools.js";

test("exposes the Context Mode tool schemas with object parameters", () => {
  assert.deepEqual(Object.keys(CONTEXT_TOOL_SCHEMAS).sort(), [
    "ctx_batch",
    "ctx_doctor",
    "ctx_execute",
    "ctx_index",
    "ctx_purge",
    "ctx_resume",
    "ctx_search",
    "ctx_stats",
  ]);
  for (const [name, schema] of Object.entries(CONTEXT_TOOL_SCHEMAS)) {
    assert.ok(schema.description.length > 20, `${name} needs a description`);
    assert.equal(schema.parameters.type, "object", `${name} parameters must be an object schema`);
  }
});
