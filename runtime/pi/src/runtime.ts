import { mkdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  AuthStorage,
  createAgentSession,
  createExtensionRuntime,
  defineTool,
  ModelRegistry,
  SessionManager,
  type AgentSession,
  type AgentSessionEvent,
  type ResourceLoader,
} from "@mariozechner/pi-coding-agent";
import { Type, type TSchema } from "typebox";
import { RpcError, RpcPeer } from "./rpc.js";
import { IdleWatchdog, resolveIdleTimeoutMs } from "./idle-watchdog.js";
import { formatToolResultContent } from "./tool-result.js";

const sdkEntry = fileURLToPath(import.meta.resolve("@mariozechner/pi-coding-agent"));
const sdkVersion: string = JSON.parse(
  readFileSync(join(dirname(sdkEntry), "..", "package.json"), "utf8"),
).version;

interface SessionRecord {
  id: string;
  session: AgentSession;
  unsubscribe: () => void;
  streaming: boolean;
  finished: boolean;
  timedOut: boolean;
  abortRequested: boolean;
  watchdog: IdleWatchdog;
  invocationId?: string;
  sequence: number;
  lastStopReason?: string;
  lastError?: string;
}

interface SessionCreateParams {
  sessionId: string;
  workspaceId: string;
  cwd: string;
  systemPrompt: string;
  model?: { provider: string; id: string };
  skills?: string[];
  tools?: string[];
  persistence?: { mode: string; directory?: string; restore?: boolean };
}

// Only tools Rust allows are exposed to Pi.
const TOOL_SCHEMAS: Record<string, { description: string; parameters: TSchema }> = {
  read_file: {
    description:
      "Read a UTF-8 text file inside the workspace. Returns the file content followed by a `[metadata]` JSON line whose `sha256` field is the whole-file BLAKE3 digest; pass that exact value as expected_hash to write_file/edit_file, never compute hashes with shell commands. Files longer than 500 lines return the first 500 lines with truncated=true and nextOffset; call again with offset=nextOffset (or pass offset/limit) to read more. sha256 is still for the whole file.",
    parameters: Type.Object({
      path: Type.String({ description: "Path relative to the workspace root" }),
      offset: Type.Optional(Type.Number({ description: "1-based first line to return (optional)" })),
      limit: Type.Optional(Type.Number({ description: "Maximum number of lines to return (optional)" })),
    }),
  },
  list_files: {
    description: "List workspace source files (skips .git, node_modules, target, dist, .build, .swiftpm, caches and binary/media assets).",
    parameters: Type.Object({
      path: Type.Optional(Type.String({ description: "Optional subdirectory relative to workspace root" })),
    }),
  },
  search_code: {
    description: "Search text workspace files for a substring or `|`/`\\|`-separated alternatives, returning path:line matches.",
    parameters: Type.Object({
      query: Type.String({ description: "Substring to search for, or alternatives separated by |" }),
      path: Type.Optional(Type.String({ description: "Optional subdirectory relative to workspace root" })),
    }),
  },
  write_file: {
    description:
      "Create or overwrite a workspace file. Overwriting an existing file requires expected_hash: pass the exact `sha256` metadata value returned by read_file (BLAKE3); a mismatch returns EDIT_CONFLICT.",
    parameters: Type.Object({
      path: Type.String({ description: "Path relative to the workspace root" }),
      content: Type.String({ description: "Full new file content" }),
      expected_hash: Type.Optional(
        Type.String({ description: "Exact `sha256` metadata value from read_file (BLAKE3) when overwriting an existing file" }),
      ),
    }),
  },
  edit_file: {
    description:
      "Apply exact-text replacements to an existing workspace file. Requires expected_hash: pass the exact `sha256` metadata value returned by read_file (BLAKE3); a mismatch returns EDIT_CONFLICT.",
    parameters: Type.Object({
      path: Type.String({ description: "Path relative to the workspace root" }),
      expected_hash: Type.String({ description: "Exact `sha256` metadata value from read_file (BLAKE3)" }),
      edits: Type.Array(
        Type.Object({
          old_text: Type.String({ description: "Exact text to replace (first occurrence)" }),
          new_text: Type.String({ description: "Replacement text" }),
        }),
      ),
    }),
  },
  run_command: {
    description:
      "Run a project command (program + args, no shell string) inside the workspace with a timeout. Use for builds/tests/git read commands; never use it to modify source files (no python/sed heredocs, redirection or tee) — use edit_file/write_file so write scope, conflict checks and the edit journal apply.",
    parameters: Type.Object({
      program: Type.String({ description: "Executable to run" }),
      args: Type.Optional(Type.Array(Type.String(), { description: "Argument list" })),
      cwd: Type.Optional(Type.String({ description: "Working directory relative to workspace root" })),
      timeout_seconds: Type.Optional(Type.Number({ description: "Timeout in seconds (1-600, default 60)" })),
    }),
  },
  get_project_info: {
    description: "Return project root, name, and detected manifest markers.",
    parameters: Type.Object({}),
  },
  submit_plan: {
    description:
      "Submit a structured plan proposal. All fields are camelCase; extra fields are rejected. Rust validates and persists the accepted plan.",
    parameters: Type.Object({
      objective: Type.String(),
      acceptanceCriteria: Type.Array(Type.Object({ id: Type.String(), description: Type.String() })),
      tasks: Type.Array(
        Type.Object({
          localId: Type.String(),
          objective: Type.String(),
          dependsOn: Type.Array(Type.String()),
          skills: Type.Array(Type.String()),
          kind: Type.Optional(Type.String({ description: "explore|analyze|specify|design|implement|test|verify|review|integrate|audit" })),
          resources: Type.Optional(Type.Array(Type.String({ description: "Exclusive resource keys, e.g. heavy_build, light_tests, llm_sessions, worktrees, integration_tests" }))),
          isolation: Type.Optional(Type.String({ description: "shared|worktree; use worktree for build-heavy independent tasks that should run in parallel (omit for shared)" })),
          writeScope: Type.Array(Type.String()),
          acceptanceIds: Type.Array(Type.String()),
        }),
      ),
    }),
  },
  submit_result: {
    description: "Submit a structured terminal result (status completed|blocked|failed, summary, optional evidence).",
    parameters: Type.Object({
      status: Type.String(),
      summary: Type.String(),
      evidence: Type.Optional(Type.Any()),
    }),
  },
};
const ALLOWED_TOOLS = new Set(Object.keys(TOOL_SCHEMAS));

type ToolBridge = (toolCallId: string, params: any) => Promise<any>;

function bridgeTool(record: SessionRecord, peer: RpcPeer, name: string): ReturnType<typeof defineTool> {
  const schema = TOOL_SCHEMAS[name];
  return defineTool({
    name,
    label: name,
    description: schema.description,
    parameters: schema.parameters,
    execute: async (toolCallId: string, params: any) => {
      const invocationId = record.invocationId;
      if (!invocationId) throw new Error("no active invocation");
      const result = await peer.request("tool.execute", {
        sessionId: record.id,
        invocationId,
        toolCallId,
        name,
        arguments: params,
      });
      if (!result?.success) {
        const code = result?.error?.code ?? "TOOL_ERROR";
        const message = result?.error?.message ?? "tool execution failed";
        throw new Error(`${code}: ${message}`);
      }
      const text = (result.content ?? [])
        .map((part: any) => (part?.type === "text" ? part.text : ""))
        .join("\n");
      const details = result.metadata ?? {};
      return { content: [{ type: "text", text: formatToolResultContent(text, details) }], details };
    },
  });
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
  private authStorage = AuthStorage.create();
  private modelRegistry = ModelRegistry.create(this.authStorage);

  constructor(private readonly peer: RpcPeer) {}

  async handle(method: string, params: any): Promise<unknown> {
    switch (method) {
      case "runtime.initialize":
        return this.initialize(params);
      case "runtime.health":
        return { ok: true, sessions: this.sessions.size };
      case "runtime.shutdown":
        return this.shutdown();
      case "models.list":
        return this.modelRegistry.getAvailable().map((m) => ({ provider: m.provider, id: m.id }));
      case "session.create":
        return this.createSession(params);
      case "session.restore":
        return this.createSession({ ...params, persistence: { ...(params.persistence ?? {}), mode: "persistent", restore: true } });
      case "session.prompt":
        return this.prompt(params);
      case "session.abort":
        return this.abort(params);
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
      capabilities: ["sessions", "streaming", "custom-tools", "abort", "usage"],
    };
  }

  private async createSession(params: SessionCreateParams): Promise<unknown> {
    const sessionId = requireString(params, "sessionId");
    const cwd = requireString(params, "cwd");
    const systemPrompt = requireString(params, "systemPrompt");
    if (this.sessions.has(sessionId)) {
      throw new RpcError(-32001, `session already exists: ${sessionId}`);
    }

    const requestedTools = params.tools ?? [];
    for (const tool of requestedTools) {
      if (!ALLOWED_TOOLS.has(tool)) {
        throw new RpcError(-32602, `tool not allowed: ${tool}`);
      }
    }

    let model = undefined;
    if (params.model) {
      model = this.modelRegistry.find(params.model.provider, params.model.id);
      if (!model) {
        throw new RpcError(-32602, `model not found: ${params.model.provider}/${params.model.id}`);
      }
    } else {
      // Do not trust a stale defaultModel in settings.json; fall back to any usable model.
      model = this.modelRegistry.getAvailable()[0] ?? this.modelRegistry.getAll()[0];
      if (!model) throw new RpcError(-32603, "no usable model configured in Pi");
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

    const customTools = requestedTools.map((name) => bridgeTool(record, this.peer, name));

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
      authStorage: this.authStorage,
      modelRegistry: this.modelRegistry,
      sessionManager,
      resourceLoader: createLoader(systemPrompt),
      tools: requestedTools,
      customTools,
    });

    record.session = session;
    record.unsubscribe = session.subscribe((event) => this.onSessionEvent(record, event));
    this.sessions.set(sessionId, record);

    const activeModel = session.model;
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
    const invocationId = record.invocationId;
    if (!invocationId) return;
    const base = { sessionId: record.id, invocationId };
    if (event.type !== "tool_execution_start" && event.type !== "tool_execution_end") {
      record.watchdog.touch();
    }

    if (event.type === "agent_start") {
      this.peer.notify("agent.started", base);
      return;
    }

    if (event.type === "message_update") {
      const delta = event.assistantMessageEvent;
      if (delta.type === "text_delta" && delta.delta) {
        this.peer.notify("agent.textDelta", {
          ...base,
          sequence: record.sequence++,
          text: delta.delta,
        });
      }
      return;
    }

    if (event.type === "message_end") {
      const message: any = event.message;
      if (message?.role === "assistant") {
        record.lastStopReason = message.stopReason;
        record.lastError = message.errorMessage;
        if (message.usage) {
          this.peer.notify("agent.usage", { ...base, usage: message.usage });
        }
      }
      return;
    }

    if (event.type === "tool_execution_start") {
      record.watchdog.toolStarted();
      this.peer.notify("agent.toolStarted", {
        ...base,
        toolCallId: event.toolCallId,
        name: event.toolName,
        arguments: event.args,
      });
      return;
    }

    if (event.type === "tool_execution_end") {
      record.watchdog.toolFinished();
      this.peer.notify("agent.toolFinished", {
        ...base,
        toolCallId: event.toolCallId,
        name: event.toolName,
        isError: event.isError,
      });
    }
  }
}
