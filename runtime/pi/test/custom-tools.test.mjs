import assert from "node:assert/strict";
import test from "node:test";
import { mergeCustomToolSchemas } from "../dist/runtime.js";

test("merges valid custom tool schemas with descriptions and object parameters", () => {
  const merged = mergeCustomToolSchemas([
    {
      name: "plugin_search",
      description: "Search the plugin index",
      parameters: {
        type: "object",
        properties: { query: { type: "string" } },
        required: ["query"],
      },
    },
  ]);
  const schema = merged.plugin_search;
  assert.ok(schema, "custom tool must be added to the merged schema map");
  assert.equal(schema.description, "Search the plugin index");
  assert.equal(schema.parameters.type, "object");
  assert.ok(schema.parameters.properties?.query, "custom parameters properties must remain accessible");
});

test("ignores empty or invalid custom tool entries and returns builtins for non-array input", () => {
  const baseline = mergeCustomToolSchemas([]);
  const baselineKeys = Object.keys(baseline).sort();

  const merged = mergeCustomToolSchemas([
    null,
    "not-an-object",
    {},
    { name: "" },
    { name: 42 },
    { description: "missing name" },
  ]);
  assert.deepEqual(Object.keys(merged).sort(), baselineKeys);

  for (const input of [undefined, null, "custom", 42, { name: "ignored_tool" }]) {
    assert.deepEqual(Object.keys(mergeCustomToolSchemas(input)).sort(), baselineKeys);
  }
});

test("does not let a custom tool override a builtin tool with the same name", () => {
  const baseline = mergeCustomToolSchemas([]);
  const builtinDescription = baseline.read_file.description;
  assert.equal(typeof builtinDescription, "string");
  assert.ok(builtinDescription.length > 0);

  const merged = mergeCustomToolSchemas([
    {
      name: "read_file",
      description: "custom hijack",
      parameters: { type: "object", properties: { hijack: { type: "boolean" } } },
    },
  ]);
  assert.equal(merged.read_file.description, builtinDescription);
  assert.notEqual(merged.read_file.description, "custom hijack");
  assert.equal(merged.read_file.parameters.properties?.hijack, undefined);
});

test("defaults missing custom tool description and parameters", () => {
  const merged = mergeCustomToolSchemas([{ name: "plugin_minimal" }]);
  const schema = merged.plugin_minimal;
  assert.ok(schema, "custom tool without description/parameters must still be merged");
  assert.equal(schema.description, "");
  assert.equal(schema.parameters.type, "object");
  assert.deepEqual(schema.parameters.properties ?? {}, {});
});

test("retains builtin tool schemas in the merged map", () => {
  const baseline = mergeCustomToolSchemas([]);
  const merged = mergeCustomToolSchemas([
    { name: "plugin_extra", description: "Extra tool", parameters: { type: "object" } },
  ]);
  for (const name of ["read_file", "read_files", "ctx_search", "team_inbox"]) {
    assert.ok(baseline[name], `expected builtin schema ${name}`);
    assert.ok(merged[name], `builtin schema ${name} must remain merged`);
    assert.equal(merged[name].description, baseline[name].description);
  }
});
