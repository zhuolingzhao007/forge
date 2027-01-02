import { mkdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  AuthStorage,
  createAgentSession,
  createExtensionRuntime,
  getAgentDir,
  ModelRegistry,
  SessionManager,
  type AgentSession,
  type AgentSessionEvent,
  type ResourceLoader,
} from "@mariozechner/pi-coding-agent";
import { RpcError, RpcPeer } from "./rpc.js";
import { IdleWatchdog, resolveIdleTimeoutMs } from "./idle-watchdog.js";
import { syncProviderAuthEnv } from "./provider-auth.js";
import { ModelConfigStampCache } from "./model-config.js";
import { parseThinkingLevel, type ThinkingLevel } from "./thinking.js";

import { bridgeTool } from "./tool-bridge.js";
import { mergeCustomToolSchemas } from "./tool-schemas.js";
import { relaySessionEvent, type SessionEventState } from "./session-events.js";
export { mergeCustomToolSchemas } from "./tool-schemas.js";

const sdkEntry = fileURLToPath(import.meta.resolve("@mariozechner/pi-coding-agent"));
const sdkVersion: string = JSON.parse(
  readFileSync(join(dirname(sdkEntry), "..", "package.json"), "utf8"),
).version;

// Default to long prompt-cache retention when the caller did not set one explicitly so
// multi-worker and retry turns stay warm across >5-minute verification windows.
if (!process.env.PI_CACHE_RETENTION) {
  process.env.PI_CACHE_RETENTION = "long";
}

interface SessionRecord extends SessionEventState {
  invocationId?: string;
  model?: { provider: string; id: string };
  session: AgentSession;
  unsubscribe: () => void;
  streaming: boolean;
  finished: boolean;
  timedOut: boolean;
  abortRequested: boolean;
  watchdog: IdleWatchdog;
}

interface SessionCreateParams {
  sessionId: string;
  workspaceId: string;
  cwd: string;
  systemPrompt: string;
  model?: { provider: string; id: string };
  thinkingLevel?: string;
  skills?: string[];
  tools?: string[];
  customTools?: Array<{ name: string; description?: string; parameters?: unknown }>;
  persistence?: { mode: string; directory?: string; restore?: boolean };
}

function createLoader(systemPrompt: string): ResourceLoader {
  return {
    getExtensions: () => ({ extensions: [], errors: [], runtime: createExtensionRuntime() }),
    getSkills: () => ({ skills: [], diagnostics: [] }),
    getPrompts: () => ({ prompts: [], diagnostics: [] }),
    getThemes: () => ({ themes: [], diagnostics: [] }),
    getAgentsFiles: () => ({ agentsFiles: [] }),
    getSystemPrompt: () => systemPrompt,
    getAppendSystemPrompt: () => [],
    extendResources: () => {},
    reload: async () => {},
  };
}

function requireString(params: any, key: string): string {
  const value = params?.[key];
  if (typeof value !== "string" || value.length === 0) {
    throw new RpcError(-32602, `missing required string parameter: ${key}`);
  }
  return value;
}

export class PiRuntimeAdapter {
  private sessions = new Map<string, SessionRecord>();
  private agentDir: string;
  private authStorage: AuthStorage;
  private modelRegistry: ModelRegistry;
  private modelConfigCache: ModelConfigStampCache;

  constructor(private readonly peer: RpcPeer) {
    this.agentDir = getAgentDir();
    syncProviderAuthEnv(this.agentDir);
    this.authStorage = AuthStorage.create(join(this.agentDir, "auth.json"));
    this.modelRegistry = ModelRegistry.create(this.authStorage, join(this.agentDir, "models.json"));
    this.modelConfigCache = new ModelConfigStampCache(this.agentDir);
  }

  private reloadModels(): void {
    const stamp = this.modelConfigCache.pendingChange();
    if (stamp === undefined) return;
    syncProviderAuthEnv(this.agentDir);
    this.authStorage.reload();
    this.modelRegistry.refresh();
    this.modelConfigCache.commit(stamp);
  }

  async handle(method: string, params: any): Promise<unknown> {
    switch (method) {
      case "runtime.initialize":
        return this.initialize(params);
      case "runtime.health":
        return { ok: true, sessions: this.sessions.size };
      case "runtime.shutdown":
        return this.shutdown();
      case "models.list": {
        this.reloadModels();
        return this.modelRegistry.getAvailable().map((m) => ({ provider: m.provider, id: m.id }));
      }
      case "session.create":
        return this.createSession(params);
      case "session.restore":
        return this.createSession({ ...params, persistence: { ...(params.persistence ?? {}), mode: "persistent", restore: true } });
      case "session.prompt":
        return this.prompt(params);
      case "session.steer":
        return this.steer(params);
      case "session.abort":
        return this.abort(params);
      case "session.compact":
        return this.compact(params);
      case "session.close":
        return this.closeSession(params);
      default:
        throw new RpcError(-32601, `method not found: ${method}`);
    }
  }

  private initialize(params: any) {
    if (params?.protocolVersion !== "1.0") {
      throw new RpcError(-32000, `unsupported protocol version: ${params?.protocolVersion}`);
    }
    return {
      protocolVersion: "1.0",
      runtime: "pi",
      sdkVersion,
      capabilities: ["sessions", "streaming", "custom-tools", "abort", "usage", "steer"],
    };
  }

  private async createSession(params: SessionCreateParams): Promise<unknown> {
    const sessionId = requireString(params, "sessionId");
    const cwd = requireString(params, "cwd");
    const systemPrompt = requireString(params, "systemPrompt");
    if (this.sessions.has(sessionId)) {
      throw new RpcError(-32001, `session already exists: ${sessionId}`);
    }

    const toolSchemas = mergeCustomToolSchemas(params.customTools);
    const requestedTools = params.tools ?? [];
    for (const tool of requestedTools) { if (!Object.prototype.hasOwnProperty.call(toolSchemas, tool)) throw new RpcError(-32602, `tool not allowed: ${tool}`); }
    let thinkingLevel: ThinkingLevel | undefined;
    try {
      thinkingLevel = parseThinkingLevel(params.thinkingLevel);
    } catch (err) {
      throw new RpcError(-32602, err instanceof Error ? err.message : String(err));
    }

    // Provider settings may have changed since this long-lived child started.
    this.reloadModels();
    let model = undefined;
    if (params.model) {
      model = this.modelRegistry.find(params.model.provider, params.model.id);
      if (!model) {
        throw new RpcError(-32602, `model not found: ${params.model.provider}/${params.model.id}`);
      }
    } else {
      // Do not trust a stale defaultModel in settings.json; fall back to any usable model.
      model = this.modelRegistry.getAvailable()[0] ?? this.modelRegistry.getAll()[0];
      if (!model) {
        const configError = this.modelRegistry.getError();
        throw new RpcError(-32603, `no usable model configured in Forge${configError ? `: ${configError}` : ""}`);
      }
    }

    const record: SessionRecord = {
      id: sessionId,
      session: undefined as unknown as AgentSession,
      unsubscribe: () => {},
      streaming: false,
      finished: false,
      timedOut: false,
      abortRequested: false,
      watchdog: undefined as unknown as IdleWatchdog,
      sequence: 0,
      requestSequence: 0,
    };
    record.watchdog = new IdleWatchdog(resolveIdleTimeoutMs, (limitMs) => {
      record.timedOut = true;
      this.finishInvocation(
        record,
        record.invocationId,
        `model request idle timeout after ${limitMs}ms without progress (set FORGE_PI_IDLE_TIMEOUT_MS to adjust)`,
      );
      // Abort the SDK request so the stalled provider connection is released before the next prompt.
      void record.session.abort().catch(() => {});
    });

    const customTools = requestedTools.map((name) => bridgeTool(record, this.peer, name, toolSchemas));
    let sessionManager;
    if (params.persistence?.mode === "persistent") {
      const directory = params.persistence.directory;
      if (!directory) throw new RpcError(-32602, "persistent session requires persistence.directory");
      mkdirSync(directory, { recursive: true });
      sessionManager = params.persistence.restore
        ? SessionManager.continueRecent(cwd, directory)
        : SessionManager.create(cwd, directory);
    } else {
      sessionManager = SessionManager.inMemory(cwd);
    }

    const { session } = await createAgentSession({
      cwd,
      model,
      thinkingLevel,
      authStorage: this.authStorage,
      modelRegistry: this.modelRegistry,
      sessionManager,
      resourceLoader: createLoader(systemPrompt),
      tools: requestedTools,
      customTools,
    });

    record.session = session;
    const activeModel = session.model;
    record.model = activeModel ? { provider: activeModel.provider, id: activeModel.id } : undefined;
    record.unsubscribe = session.subscribe((event) => this.onSessionEvent(record, event));
    this.sessions.set(sessionId, record);

    return {
      sessionId,
      model: activeModel ? { provider: activeModel.provider, id: activeModel.id } : null,
      sessionFile: session.sessionFile ?? null,
    };
  }

  private prompt(params: any): unknown {
    const sessionId = requireString(params, "sessionId");
    const invocationId = requireString(params, "invocationId");
    const message = requireString(params, "message");
    const images = Array.isArray(params.images)
      ? params.images
          .filter((img: any) => img && typeof img.data === "string" && typeof img.mimeType === "string")
          .map((img: any) => ({ type: "image" as const, data: img.data, mimeType: img.mimeType }))
      : [];
    const record = this.sessions.get(sessionId);
    if (!record) throw new RpcError(-32002, `session not found: ${sessionId}`);
    if (record.streaming) throw new RpcError(-32001, `session is busy: ${sessionId}`);

    record.streaming = true;
    record.finished = false;
    record.timedOut = false;
    record.abortRequested = false;
    record.invocationId = invocationId;
    record.lastStopReason = undefined;
    record.lastError = undefined;
    record.watchdog.start();

    void (async () => {
      let failed: string | undefined;
      try {
        await record.session.prompt(message, images.length > 0 ? { images } : undefined);
      } catch (err) {
        failed = err instanceof Error ? err.message : String(err);
      }
      this.finishInvocation(record, invocationId, failed);
    })();

    return { accepted: true, invocationId };
  }

  private async steer(params: any): Promise<unknown> {
    const sessionId = requireString(params, "sessionId");
    const message = requireString(params, "message");
    const record = this.sessions.get(sessionId);
    if (!record) throw new RpcError(-32002, `session not found: ${sessionId}`);
    if (!record.streaming) throw new RpcError(-32001, `session is not streaming: ${sessionId}`);
    await record.session.steer(message);
    record.watchdog.touch();
    return { steered: true };
  }

  private finishInvocation(record: SessionRecord, invocationId: string | undefined, failed?: string): void {
    if (!record.streaming || record.finished || record.invocationId !== invocationId) return;
    record.finished = true;
    record.watchdog.stop();
    const base = { sessionId: record.id, invocationId };
    if (record.timedOut) {
      this.peer.notify("agent.failed", {
        ...base,
        error: failed ?? record.lastError ?? "model request idle timeout",
      });
    } else if (record.abortRequested || record.lastStopReason === "aborted") {
      this.peer.notify("agent.aborted", base);
    } else if (failed || record.lastStopReason === "error") {
      this.peer.notify("agent.failed", {
        ...base,
        error: failed ?? record.lastError ?? "model returned an error",
      });
    } else {
      this.peer.notify("agent.completed", base);
    }
    record.streaming = false;
    record.invocationId = undefined;
  }

  private async abort(params: any): Promise<unknown> {
    const sessionId = requireString(params, "sessionId");
    const record = this.sessions.get(sessionId);
    if (!record) throw new RpcError(-32002, `session not found: ${sessionId}`);
    record.abortRequested = true;
    record.watchdog.stop();
    await record.session.abort();
    return {};
  }

  private async compact(params: any): Promise<unknown> {
    const sessionId = requireString(params, "sessionId");
    const record = this.sessions.get(sessionId);
    if (!record) throw new RpcError(-32002, `session not found: ${sessionId}`);
    if (record.streaming) throw new RpcError(-32001, `session is busy: ${sessionId}`);
    const customInstructions =
      typeof params.customInstructions === "string" && params.customInstructions.trim()
        ? params.customInstructions.trim()
        : undefined;
    const result = await record.session.compact(customInstructions);
    return {
      summary: result.summary,
      firstKeptEntryId: result.firstKeptEntryId,
      tokensBefore: result.tokensBefore,
      contextUsage: record.session.getContextUsage() ?? null,
    };
  }

  private async closeSession(params: any): Promise<unknown> {
    const sessionId = requireString(params, "sessionId");
    const record = this.sessions.get(sessionId);
    if (!record) return { closed: false };
    record.watchdog.stop();
    if (record.streaming) {
      record.abortRequested = true;
      try {
        await record.session.abort();
      } catch {
        // session is going away regardless
      }
    }
    record.unsubscribe();
    record.session.dispose();
    this.sessions.delete(sessionId);
    return { closed: true };
  }

  private shutdown(): unknown {
    this.disposeAll();
    return { ok: true };
  }

  disposeAll(): void {
    for (const [id, record] of this.sessions) {
      try {
        record.watchdog.stop();
        record.unsubscribe();
        record.session.dispose();
      } catch (err) {
        console.error(`[runtime] failed to dispose session ${id}: ${String(err)}`);
      }
    }
    this.sessions.clear();
  }

  private onSessionEvent(record: SessionRecord, event: AgentSessionEvent): void {
    relaySessionEvent(record, event, this.peer);
  }
}
