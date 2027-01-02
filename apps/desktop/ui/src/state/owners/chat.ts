import { signal } from "nsh";
import type { ExecutionMode } from "../../api/generated";
import type {
  ContextUsage,
  EventItem,
  FileItem,
  LiveRun,
  Report,
  RunMeta,
  RunPlan,
  ToolCallItem,
  Usage,
  VerificationItem,
} from "../../types";
import { createStateCommands, toPublicState } from "../publicState";

/** Current conversation configuration, draft and run projections. */
export function createChatState() {
  const model = signal("auto");
  const approvalPolicy = signal("allow");
  const thinkingLevel = signal("medium");
  const agent = signal("auto");
  const executionMode = signal<ExecutionMode>("auto");
  const teamPipeline = signal("quick");
  const draft = signal("");
  const activeRuns = signal<string[]>([]);
  const liveRuns = signal<Record<string, LiveRun>>({});
  const events = signal<EventItem[]>([]);
  const toolCalls = signal<ToolCallItem[]>([]);
  const files = signal<FileItem[]>([]);
  const report = signal<Report | null>(null);
  const verification = signal<VerificationItem[]>([]);
  const plan = signal<RunPlan | null>(null);
  const runMeta = signal<RunMeta | null>(null);
  const usage = signal<Usage | null>(null);
  const contextUsage = signal<ContextUsage | null>(null);
  const taskAlerts = signal<Record<string, "done" | "failed" | "needs_input">>({});
  const expandedTools = signal<Record<string, boolean>>({});
  const state = {
    model, approvalPolicy, thinkingLevel, agent, executionMode, teamPipeline, draft, activeRuns,
    liveRuns, events, toolCalls, files, report, verification, plan, runMeta, usage, contextUsage,
    taskAlerts, expandedTools,
  };
  return { view: toPublicState(state), commands: createStateCommands(state) };
}

export type ChatState = ReturnType<typeof createChatState>;
