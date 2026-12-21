import { readFileSync } from "node:fs";
import { join } from "node:path";

/** Must match provider_env_var in ui-native/src/ui_settings.rs. */
export function providerAuthEnv(provider: string): string {
  let suffix = "";
  for (const byte of Buffer.from(provider, "utf8")) {
    suffix += byte.toString(16).toUpperCase().padStart(2, "0");
  }
  return `FORGE_PI_AUTH_${suffix}`;
}

const injected = new Map<string, string>();

/**
 * Inject Forge-managed API keys for Pi's models.json environment references.
 * The child process is disposable, so these secrets never enter the parent
 * Forge process or get logged. Removed credentials are also removed here.
 */
export function syncProviderAuthEnv(agentDir: string): void {
  const desired = new Map<string, string>();
  try {
    const auth = JSON.parse(readFileSync(join(agentDir, "auth.json"), "utf8")) as Record<string, any>;
    for (const [provider, credential] of Object.entries(auth)) {
      if (credential?.type === "api_key" && typeof credential.key === "string" && credential.key.length > 0) {
        desired.set(providerAuthEnv(provider), credential.key);
      }
    }
  } catch {
    // AuthStorage reports malformed credentials through the SDK diagnostics.
  }

  for (const [name, previous] of injected) {
    if (!desired.has(name) && process.env[name] === previous) delete process.env[name];
  }
  for (const [name, key] of desired) process.env[name] = key;
  injected.clear();
  for (const [name, key] of desired) injected.set(name, key);
}
