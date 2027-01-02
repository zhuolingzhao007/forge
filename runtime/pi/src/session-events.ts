import type { AgentSession, AgentSessionEvent } from "@mariozechner/pi-coding-agent";
import type { IdleWatchdog } from "./idle-watchdog.js";
import type { RpcPeer } from "./rpc.js";

/** Mutable stream state has one writer: the SDK event relay. */
export interface SessionEventState {
  readonly id: string;
  readonly invocationId?: string;
  sequence: number;
  lastStopReason?: string;
  lastError?: string;
  readonly model?: { provider: string; id: string };
  requestSequence: number;
  currentRequest?: { requestId: string; startedAt: number; firstTokenAt?: number };
  readonly session: Pick<AgentSession, "getContextUsage">;
  readonly watchdog: Pick<IdleWatchdog, "touch" | "toolStarted" | "toolFinished">;
}

export function relaySessionEvent(record: SessionEventState, event: AgentSessionEvent, peer: Pick<RpcPeer, "notify">): void {
  const invocationId = record.invocationId;
  if (!invocationId) return;
  const base = { sessionId: record.id, invocationId };
  if (event.type !== "tool_execution_start" && event.type !== "tool_execution_end") {
    record.watchdog.touch();
  }

  if (event.type === "agent_start") {
    peer.notify("agent.started", base);
    return;
  }

  if ((event as any).type === "message_start") {
    const message: any = (event as any).message;
    if (message?.role === "assistant") {
      record.currentRequest = {
        requestId: `${record.id}-req-${++record.requestSequence}`,
        startedAt: typeof message.timestamp === "number" ? message.timestamp : Date.now(),
      };
    }
    return;
  }

  if (event.type === "message_update") {
    const delta: any = event.assistantMessageEvent;
    if (record.currentRequest && record.currentRequest.firstTokenAt === undefined && delta?.type && delta.type !== "start" && delta.type !== "done") {
      record.currentRequest.firstTokenAt = Date.now();
    }
    if (delta.type === "text_delta" && delta.delta) {
      peer.notify("agent.textDelta", {
        ...base,
        sequence: record.sequence++,
        text: delta.delta,
      });
    } else if (delta.type === "thinking_delta" && delta.delta) {
      peer.notify("agent.thinkingDelta", {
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
      const endedAt = Date.now();
      const current = record.currentRequest;
      const startedAt = current?.startedAt ?? (typeof message.timestamp === "number" ? message.timestamp : endedAt);
      const firstTokenAt = current?.firstTokenAt;
      const requestId = current?.requestId ?? `${record.id}-req-${++record.requestSequence}`;
      const usage = message.usage ?? {};
      const content: any[] = Array.isArray(message.content) ? message.content : [];
      let toolJsonChars = 0;
      let codeChars = 0;
      let proseChars = 0;
      for (const part of content) {
        if (part?.type === "toolCall") {
          toolJsonChars += (part.name?.length ?? 0) + JSON.stringify(part.arguments ?? {}).length;
        } else if (part?.type === "text" && typeof part.text === "string") {
          let inCode = false;
          for (const line of part.text.split("\n")) {
            if (line.trimStart().startsWith("```")) {
              inCode = !inCode;
              continue;
            }
            if (inCode) codeChars += line.length + 1;
            else proseChars += line.length + 1;
          }
        }
      }
      const timing = {
        requestId,
        model: record.model ?? null,
        startedAt,
        firstTokenMs: firstTokenAt !== undefined ? Math.max(0, firstTokenAt - startedAt) : null,
        generationMs: firstTokenAt !== undefined ? Math.max(0, endedAt - firstTokenAt) : null,
        totalMs: Math.max(0, endedAt - startedAt),
        stopReason: message.stopReason ?? null,
        toolCallCount: content.filter((part) => part?.type === "toolCall").length,
        inputTokens: typeof usage.input === "number" ? usage.input : null,
        outputTokens: typeof usage.output === "number" ? usage.output : null,
        cacheReadTokens: typeof usage.cacheRead === "number" ? usage.cacheRead : null,
        cacheWriteTokens: typeof usage.cacheWrite === "number" ? usage.cacheWrite : null,
        reasoningTokens:
          typeof usage.reasoning === "number"
            ? usage.reasoning
            : typeof usage.reasoningTokens === "number"
              ? usage.reasoningTokens
              : null,
        outputBreakdown: {
          toolCallTokens: Math.ceil(toolJsonChars / 4),
          codeTokens: Math.ceil(codeChars / 4),
          explanationTokens: Math.ceil(proseChars / 4),
          otherTokens: 0,
        },
      };
      record.currentRequest = undefined;
      const contextUsage = record.session.getContextUsage() ?? null;
      if (message.usage) {
        peer.notify("agent.usage", { ...base, usage: message.usage, timing, contextUsage });
      } else {
        peer.notify("agent.usage", { ...base, timing, contextUsage });
      }
    }
    return;
  }

  if (event.type === "compaction_start") {
    peer.notify("agent.compactionStart", { ...base, reason: event.reason });
    return;
  }

  if (event.type === "compaction_end") {
    peer.notify("agent.compactionEnd", {
      ...base,
      reason: event.reason,
      result: event.result ?? null,
      aborted: event.aborted,
      willRetry: event.willRetry,
      errorMessage: event.errorMessage ?? null,
      contextUsage: record.session.getContextUsage() ?? null,
    });
    return;
  }

  if (event.type === "auto_retry_start") {
    peer.notify("agent.retryStart", {
      ...base,
      attempt: event.attempt,
      maxAttempts: event.maxAttempts,
      delayMs: event.delayMs,
      errorMessage: event.errorMessage,
    });
    return;
  }

  if (event.type === "auto_retry_end") {
    peer.notify("agent.retryEnd", {
      ...base,
      success: event.success,
      attempt: event.attempt,
      finalError: event.finalError ?? null,
    });
    return;
  }

  if (event.type === "tool_execution_start") {
    record.watchdog.toolStarted();
    peer.notify("agent.toolStarted", {
      ...base,
      toolCallId: event.toolCallId,
      name: event.toolName,
      arguments: event.args,
    });
    return;
  }

  if (event.type === "tool_execution_end") {
    record.watchdog.toolFinished();
    peer.notify("agent.toolFinished", {
      ...base,
      toolCallId: event.toolCallId,
      name: event.toolName,
      isError: event.isError,
    });
  }
}
