import assert from "node:assert/strict";
import { mkdtempSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { modelConfigStamp, ModelConfigStampCache } from "../dist/model-config.js";

function tempDir(t) {
  const dir = mkdtempSync(join(tmpdir(), "forge-model-config-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

test("model config stamps change only when models.json or auth.json changes", (t) => {
  const dir = tempDir(t);

  const missing = modelConfigStamp(dir);
  assert.equal(missing, modelConfigStamp(dir));

  writeFileSync(join(dir, "models.json"), '{"providers":{}}');
  const withModels = modelConfigStamp(dir);
  assert.notEqual(withModels, missing);
  assert.equal(withModels, modelConfigStamp(dir));

  writeFileSync(join(dir, "auth.json"), '{"custom":{"type":"api_key","key":"one"}}');
  const withAuth = modelConfigStamp(dir);
  assert.notEqual(withAuth, withModels);

  writeFileSync(join(dir, "auth.json"), '{"custom":{"type":"api_key","key":"two"}}');
  assert.notEqual(modelConfigStamp(dir), withAuth);

  // Unrelated files must not invalidate the cached Pi model config.
  const beforeUnrelated = modelConfigStamp(dir);
  writeFileSync(join(dir, "settings.json"), '{"theme":"dark"}');
  assert.equal(modelConfigStamp(dir), beforeUnrelated);

  unlinkSync(join(dir, "models.json"));
  assert.notEqual(modelConfigStamp(dir), beforeUnrelated);
});

test("stamp cache reports a change once and commits only on success", (t) => {
  const dir = tempDir(t);
  const cache = new ModelConfigStampCache(dir);

  assert.equal(cache.pendingChange(), undefined);
  const initial = cache.current;

  writeFileSync(join(dir, "models.json"), '{"providers":{}}');
  const firstChange = cache.pendingChange();
  assert.notEqual(firstChange, undefined);
  assert.notEqual(firstChange, initial);
  // Until the reload is committed, the same change keeps being reported.
  assert.equal(cache.pendingChange(), firstChange);
  assert.equal(cache.current, initial);

  cache.commit(firstChange);
  assert.equal(cache.current, firstChange);
  assert.equal(cache.pendingChange(), undefined);

  writeFileSync(join(dir, "auth.json"), '{"custom":{"type":"api_key","key":"one"}}');
  const secondChange = cache.pendingChange();
  assert.notEqual(secondChange, undefined);
  assert.notEqual(secondChange, firstChange);

  // reset() re-baselines without requiring a reload.
  cache.reset();
  assert.equal(cache.current, secondChange);
  assert.equal(cache.pendingChange(), undefined);
});

test("stamp cache constructor snapshots existing files and uses injected reader", () => {
  let stamp = "first";
  let reads = 0;
  const cache = new ModelConfigStampCache("/unused", () => {
    reads += 1;
    return stamp;
  });
  assert.equal(reads, 1);
  assert.equal(cache.current, "first");
  assert.equal(cache.pendingChange(), undefined);
  assert.equal(reads, 2);

  stamp = "second";
  assert.equal(cache.pendingChange(), "second");
  cache.commit("second");
  assert.equal(cache.pendingChange(), undefined);
});
