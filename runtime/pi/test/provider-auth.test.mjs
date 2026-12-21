import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { providerAuthEnv, syncProviderAuthEnv } from "../dist/provider-auth.js";

test("provider auth environment names are stable and match Forge's hex encoding", () => {
  assert.equal(providerAuthEnv("magpie"), "FORGE_PI_AUTH_6D6167706965");
  assert.equal(providerAuthEnv("my-provider"), "FORGE_PI_AUTH_6D792D70726F7669646572");
});

test("syncs API keys into the Pi child environment and removes stale keys", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "forge-provider-auth-"));
  t.after(() => {
    syncProviderAuthEnv(dir);
    rmSync(dir, { recursive: true, force: true });
  });
  const name = providerAuthEnv("custom");
  writeFileSync(join(dir, "auth.json"), JSON.stringify({ custom: { type: "api_key", key: "secret-one" } }));
  syncProviderAuthEnv(dir);
  assert.equal(process.env[name], "secret-one");

  writeFileSync(join(dir, "auth.json"), JSON.stringify({ custom: { type: "api_key", key: "secret-two" } }));
  syncProviderAuthEnv(dir);
  assert.equal(process.env[name], "secret-two");

  writeFileSync(join(dir, "auth.json"), "{}");
  syncProviderAuthEnv(dir);
  assert.equal(process.env[name], undefined);
});
