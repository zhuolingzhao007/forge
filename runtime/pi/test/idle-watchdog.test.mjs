import assert from "node:assert/strict";
import test from "node:test";
import { DEFAULT_IDLE_TIMEOUT_MS, IdleWatchdog, resolveIdleTimeoutMs } from "../dist/idle-watchdog.js";

test("resolveIdleTimeoutMs parses positive numbers and falls back otherwise", () => {
  assert.equal(resolveIdleTimeoutMs("5000"), 5000);
  assert.equal(resolveIdleTimeoutMs(undefined), DEFAULT_IDLE_TIMEOUT_MS);
  assert.equal(resolveIdleTimeoutMs("0"), DEFAULT_IDLE_TIMEOUT_MS);
  assert.equal(resolveIdleTimeoutMs("-1"), DEFAULT_IDLE_TIMEOUT_MS);
  assert.equal(resolveIdleTimeoutMs("abc"), DEFAULT_IDLE_TIMEOUT_MS);
});

test("fires after an idle gap and is cancelled by touch or stop", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const fired = [];
  const watchdog = new IdleWatchdog(() => 100, (limit) => fired.push(limit));
  watchdog.start();
  t.mock.timers.tick(90);
  watchdog.touch();
  t.mock.timers.tick(90);
  assert.deepEqual(fired, []);
  t.mock.timers.tick(10);
  assert.deepEqual(fired, [100]);

  const second = [];
  const stopped = new IdleWatchdog(() => 100, (limit) => second.push(limit));
  stopped.start();
  stopped.stop();
  t.mock.timers.tick(200);
  assert.deepEqual(second, []);
});

test("tool execution pauses the idle timer until the tool finishes", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const fired = [];
  const watchdog = new IdleWatchdog(() => 100, (limit) => fired.push(limit));
  watchdog.start();
  t.mock.timers.tick(50);
  watchdog.toolStarted();
  t.mock.timers.tick(500);
  assert.deepEqual(fired, [], "long-running tool must not trip the model idle timeout");
  watchdog.toolFinished();
  t.mock.timers.tick(99);
  assert.deepEqual(fired, []);
  t.mock.timers.tick(1);
  assert.deepEqual(fired, [100]);
});
