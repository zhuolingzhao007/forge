const assert = require("node:assert/strict");
const { test } = require("node:test");
const extension = require("../.omp/extensions/forge-delivery.js");

function fixture(exec) {
  let tool;
  let command;
  const schema = new Proxy(() => schema, { get: () => schema });
  extension({
    zod: schema, exec,
    registerTool(value) { tool = value; },
    registerCommand(_name, value) { command = value; },
  });
  return { tool, command };
}

test("publishing preserves literal arguments and cancellation", async () => {
  const signal = new AbortController().signal;
  const { tool } = fixture(async (file, args, options) => {
    assert.equal(file, "python3");
    assert.deepEqual(args, ["scripts/delivery.py", "publish", "--title", "fix: $(literal) `title`", "--body-file", "/tmp/body with spaces.md"]);
    assert.equal(options.cwd, "/task");
    assert.equal(options.signal, signal);
    return { code: 0, stdout: '{"status":"tracking"}' };
  });
  const result = await tool.execute("id", { action: "publish", title: "fix: $(literal) `title`", bodyFile: "/tmp/body with spaces.md" }, signal, undefined, { cwd: "/task" });
  assert.equal(result.isError, undefined);
  assert.match(result.content[0].text, /tracking/);
});

test("a failed local validation reaches the agent as an error", async () => {
  const { tool } = fixture(async () => ({ code: 2, stdout: '{"error":"Current source has no successful local validation"}' }));
  const result = await tool.execute("id", { action: "publish", title: "fix", bodyFile: "/body" }, undefined, undefined, { cwd: "/task" });
  assert.equal(result.isError, true);
  assert.match(result.content[0].text, /no successful local validation/);
});

test("a background watch continues through pending states until CI completes", async () => {
  const states = ["pending", "pending", "ready"];
  let job;
  const controller = new AbortController();
  const { tool } = fixture(async (_file, args, options) => {
    assert.deepEqual(args, ["scripts/delivery.py", "watch"]);
    assert.equal(options.signal, controller.signal);
    return { code: 0, stdout: JSON.stringify({ status: states.shift() }) };
  });
  const ctx = { cwd: "/task", startAsyncJob(_name, run) { job = run; return "job-1"; } };
  const result = await tool.execute("id", { action: "watch" }, undefined, undefined, ctx);
  assert.match(result.content[0].text, /job-1/);
  assert.match(await job({ signal: controller.signal, reportProgress() {} }), /ready/);
  assert.equal(states.length, 0);
});

test("cancelling a background watch prevents another CI poll", async () => {
  const controller = new AbortController();
  let calls = 0;
  let job;
  const { tool } = fixture(async () => {
    calls++;
    controller.abort();
    return { code: 0, stdout: '{"status":"pending"}' };
  });
  await tool.execute("id", { action: "watch" }, undefined, undefined, {
    cwd: "/task", startAsyncJob(_name, run) { job = run; return "job-1"; },
  });
  await assert.rejects(job({ signal: controller.signal }), { name: "AbortError" });
  assert.equal(calls, 1);
});

test("missing publish inputs and unsupported slash commands have no side effects", async () => {
  const { tool, command } = fixture(() => assert.fail("A process should not start"));
  const result = await tool.execute("id", { action: "publish" }, undefined, undefined, { cwd: "/task" });
  assert.equal(result.isError, true);
  const notices = [];
  await command.handler("merge", { ui: { notify(...args) { notices.push(args); } } });
  assert.equal(notices[0][1], "warning");
});
