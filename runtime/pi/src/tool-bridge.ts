import { defineTool } from "@mariozechner/pi-coding-agent";
import type { ToolSchema } from "./custom-tools.js";
import type { RpcPeer } from "./rpc.js";
import { formatToolResultContent } from "./tool-result.js";

/** The bridge only reads invocation identity, never the SDK session lifecycle. */
interface ToolInvocation {
  readonly id: string;
  readonly invocationId?: string;
}

export function bridgeTool(record: ToolInvocation, peer: Pick<RpcPeer, "request">, name: string, toolSchemas: Record<string, ToolSchema>): ReturnType<typeof defineTool> {
  const schema = toolSchemas[name];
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
      const texts: string[] = [];
      const parts: any[] = [];
      const details = result.metadata ?? {};
      for (const part of Array.isArray(result.content) ? result.content : []) {
        if (part?.type === "text") {
          texts.push(typeof part.text === "string" ? part.text : "");
        } else if (part?.type === "image" && typeof part.data === "string" && part.data.length > 0) {
          parts.push({ type: "image", data: part.data, mimeType: part.mimeType || "image/png" });
        }
      }
      const text = formatToolResultContent(texts.filter((t) => t !== "").join("\n"), details);
      parts.push({ type: "text", text });
      return { content: parts, details };
    },
  });
}
