import { Text, View, signal } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import { currentActivity, formatVerifyDuration, taskSummary, verificationChipLabel, verificationChipTone, type WorkerEntry } from "../../lib/timeline";
import type { MissionAttemptVerification, MissionTraceItem, UiTool } from "../../types";
import { stepsToChatBlocks } from "../../lib/timeline";
import { statusLabel } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { FlowBlocks } from "./FlowBlocks";

const AVATAR_CLASSES = [
  "bg-accent-weak text-accent",
  "bg-success-weak text-success",
  "bg-warning-weak text-warning",
  "bg-surface-2 text-muted-foreground",
];

/** One card holding parallel workers: two compact lines per worker, expandable to its own execution flow. */
export function WorkerPanel(props: {
  title: () => string;
  sub: () => string;
  entries: () => WorkerEntry[];
  trace: () => MissionTraceItem[];
  toolsFor: (attemptId: string) => UiTool[] | undefined;
  onLoadTools: (attemptId: string) => void;
  expanded: (key: string) => boolean | undefined;
  onExpandedChange: (key: string, value: boolean) => void;
  expandedShared: (key: string) => boolean | undefined;
  onExpandedShared: (key: string, value: boolean) => void;
  onSteer: (attemptId: string, message: string) => void;
  onTakeover: (attemptId: string) => void;
  onHandback: (attemptId: string, summary?: string) => void;
  testIDPrefix?: string;
}) {
  const isOpen = (e: WorkerEntry) => {
    const explicit = props.expanded("worker-open:" + e.key);
    if (explicit !== undefined) return explicit;
    const st = e.attempt?.status;
    return st === "running" || st === "queued" || st === "takeover";
  };
  const toggle = (e: WorkerEntry) => {
    const next = !isOpen(e);
    props.onExpandedChange("worker-open:" + e.key, next);
    if (next && e.attempt) props.onLoadTools(e.attempt.id);
  };
  const steerDraft = signal<Record<string, string>>({});
  const failReason = (e: WorkerEntry) => {
    const r = e.attempt?.reason || e.attempt?.summary || e.attempt?.verification?.summary || "";
    return r.replace(/^verification failed\s+L\d:\s*/, "").trim().slice(0, 110);
  };
  const summary = (e: WorkerEntry) => {
    const s = taskSummary(e.task, e.attempt);
    if (s) return s;
    if (e.attempt) {
      return currentActivity(e.attempt.id, props.trace()) || "正在执行…";
    }
    return "";
  };

  return (
    <View class="flex-col rounded-[12px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 px-3.5 py-2.5 border-b border-border bg-surface-2">
        <View class="text-accent">
          <Icon name="users" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>
          {props.title()}
        </Text>
        <Text class="text-[11.5px] text-muted-foreground flex-1 truncate" style={{ minWidth: 0 }}>
          {props.sub()}
        </Text>
      </View>

      <Each of={props.entries()} key={(e) => e.key}>
        {(entry, idx) => {
          const e = () => entry();
          const st = () => e().attempt?.status || e().task.status;
          const isRunning = () => st() === "running" || st() === "queued" || st() === "verifying";
          const isDone = () => st() === "accepted" || st() === "merged";
          const taskFailed = () => st() === "rejected" || st() === "failed" || e().task.status === "failed";
          const chipLabel = () => {
            if (isDone()) return "已完成";
            if (taskFailed()) return "失败";
            if (isRunning()) return "进行中";
            return statusLabel(st());
          };
          const chipTone = () => {
            if (isDone()) return "success" as const;
            if (taskFailed()) return "danger" as const;
            if (isRunning()) return "accent" as const;
            return "default" as const;
          };
          const attId = () => e().attempt?.id || "";
          return (
            <View class="flex-col border-b border-border px-3.5 py-3 gap-2" style={{ minWidth: 0 }}>
              <View
                class="flex-row items-start gap-2.5"
                role="button"
                accessibilityLabel={(isOpen(e()) ? "收起任务 " : "展开任务 ") + e().task.id}
                testID={(props.testIDPrefix || "worker") + "-" + e().task.id}
                onPress={() => toggle(e())}
              >
                <View
                  class={"items-center justify-center rounded-[6px] " + AVATAR_CLASSES[idx() % AVATAR_CLASSES.length]}
                  style={{ width: 24, height: 24, flexShrink: 0 }}
                >
                  <Text class="text-[10.5px]" style={{ fontWeight: 700 }}>
                    {e().task.id.replace(/^T/, "")}
                  </Text>
                </View>
                <View class="flex-1 flex-col gap-1" style={{ minWidth: 0, flex: 1 }}>
                  <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550, lineHeight: 18 }}>
                    {e().task.card.objective}
                  </Text>
                  <View class="flex-row flex-wrap items-center gap-x-2.5 gap-y-1">
                    <Text class="font-mono text-[11px] text-muted-foreground">
                      {e().task.card.writeScope.join("  ") || "验证 / 只读"}
                    </Text>
                    <If when={e().task.card.dependsOn.length > 0}>
                      <Text class="text-[11px] text-faint">
                        {"依赖 " + e().task.card.dependsOn.join(", ")}
                      </Text>
                    </If>
                    <If when={!!e().attempt?.verification}>
                      <View testID={"worker-verify-badge-" + e().task.id}>
                        <Chip
                          label={verificationChipLabel(e().attempt!.verification)}
                          tone={verificationChipTone(e().attempt!.verification)}
                        />
                      </View>
                    </If>
                    <If when={isDone()}>
                      <If when={!!e().attempt && e().attempt!.tokens > 0}>
                        <Text class="text-[10.5px] text-faint">
                          {(e().attempt!.tokens / 10000).toFixed(1) + "万 tokens"}
                        </Text>
                      </If>
                    </If>
                  </View>
                  <If when={isRunning()}>
                    <View class="flex-row items-center gap-1.5">
                      <View class="animate-spin text-accent">
                        <Icon name="loader-circle" size={11} />
                      </View>
                      <Text class="text-[11.5px] text-accent flex-1 truncate" style={{ minWidth: 0 }}>
                        {currentActivity(attId(), props.trace()) || "正在处理…"}
                      </Text>
                    </View>
                  </If>
                  <If when={!isRunning() && taskFailed() && failReason(e()) !== ""}>
                    <Text class="text-[12px] text-danger truncate" style={{ minWidth: 0 }}>
                      {failReason(e())}
                    </Text>
                  </If>
                  <If when={!isRunning() && !taskFailed() && taskSummary(e().task, e().attempt) !== ""}>
                    <Text class="text-[12px] text-muted-foreground truncate">
                      {summary(e())}
                    </Text>
                  </If>
                </View>
                <View class="flex-col items-end gap-1.5 pt-[1px]" style={{ flexShrink: 0, minWidth: 62 }}>
                  <Chip label={chipLabel()} tone={chipTone()} />
                  <View class="flex-row items-center gap-1 text-faint">
                    <Text class="text-[10.5px] text-faint">{isOpen(e()) ? "收起" : "详情"}</Text>
                    <Icon name={isOpen(e()) ? "chevron-up" : "chevron-down"} size={11} />
                  </View>
                </View>
              </View>

              <If when={isOpen(e())}>
                <View class="pl-[34px] flex-col gap-2.5" style={{ minWidth: 0 }}>
                  <If when={!!e().attempt?.verification}>
                    <VerificationCard v={e().attempt!.verification!} />
                  </If>
                  <FlowBlocks
                    scope={() => "worker-" + e().key}
                    blocks={() => blocksOf(e(), props.toolsFor)}
                    running={isRunning}
                    expanded={props.expandedShared}
                    onExpandedChange={props.onExpandedShared}
                  />
                  <If when={e().attempt && (st() === "running" || st() === "queued" || st() === "takeover")}>
                    <WorkerControls
                      attemptId={attId}
                      status={st}
                      draft={() => steerDraft()[attId()] || ""}
                      setDraft={(v) => steerDraft.update((m) => ({ ...m, [attId()]: v }))}
                      onSteer={props.onSteer}
                      onTakeover={props.onTakeover}
                      onHandback={props.onHandback}
                    />
                  </If>
                </View>
              </If>
            </View>
          );
        }}
      </Each>
    </View>
  );
}

function VerificationCard(props: { v: MissionAttemptVerification }) {
  const v = () => props.v;
  return (
    <View
      class="flex-col gap-1.5 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2"
      style={{ minWidth: 0 }}
      testID="worker-verify-card"
    >
      <View class="flex-row items-center justify-between gap-2">
        <Text class="text-[11.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }} testID="worker-verify-summary">
          {v().summary}
        </Text>
        <Text class="text-[10.5px] text-faint" style={{ flexShrink: 0 }}>
          {v().skipped ? "未执行" : formatVerifyDuration(v().durationMs)}
        </Text>
      </View>
      <Each of={v().checks || []} key={(c) => c.id}>
        {(c) => (
          <View class="flex-row items-center gap-2" style={{ minWidth: 0 }} testID={"worker-verify-check-" + c().id}>
            <View class={c().outcome === "passed" ? "text-success" : "text-danger"} style={{ flexShrink: 0 }}>
              <Icon name={c().outcome === "passed" ? "circle-check" : "circle-alert"} size={11} />
            </View>
            <Text class="font-mono text-[11px] text-foreground flex-1 truncate" style={{ minWidth: 0 }}>{c().command}</Text>
            <Text class="text-[10.5px] text-muted-foreground" style={{ flexShrink: 0 }}>
              {(c().outcome === "passed" ? "通过" : c().outcome) +
                (c().exitCode !== undefined && c().exitCode !== null && c().exitCode !== 0 ? ` (exit ${c().exitCode})` : "") +
                (formatVerifyDuration(c().durationMs) ? ` · ${formatVerifyDuration(c().durationMs)}` : "")}
            </Text>
          </View>
        )}
      </Each>
    </View>
  );
}

function blocksOf(e: WorkerEntry, toolsFor: (attemptId: string) => UiTool[] | undefined) {
  const blocks = stepsToChatBlocks(e.steps);
  const full = toolsFor(e.attempt?.id || "");
  if (!full || full.length === 0) {
    const statuses = e.steps.filter((s) => s.kind === "status").slice(-2).map((s) => (s as { text: string }).text);
    if (statuses.length > 0) blocks.push({ kind: "text", text: statuses.join("\n") });
    return blocks;
  }
  // Use full tool outputs from backend once loaded.
  const out = [...blocks];
  let cursor = 0;
  for (let i = 0; i < out.length; i += 1) {
    const b = out[i];
    if (b.kind !== "tools") continue;
    const slice = full.slice(cursor, cursor + b.tools.length);
    cursor += b.tools.length;
    if (slice.length > 0) {
      out[i] = {
        kind: "tools",
        tools: slice.map((t, j) => ({
          key: t.key || String(i) + "-" + j,
          name: t.name,
          arg: t.arg,
          path: t.path || "",
          state: t.state,
          durationMs: t.durationMs,
          output: t.output,
          diff: t.diff,
          error: t.error,
        })),
      };
    }
  }
  return out;
}

function WorkerControls(props: {
  attemptId: () => string;
  status: () => string;
  draft: () => string;
  setDraft: (v: string) => void;
  onSteer: (attemptId: string, message: string) => void;
  onTakeover: (attemptId: string) => void;
  onHandback: (attemptId: string, summary?: string) => void;
}) {
  return (
    <View class="flex-row items-center gap-1.5 flex-wrap pt-1">
      <View class="rounded-[7px] border border-border bg-surface px-2 flex-1" style={{ minWidth: 180, height: 30 }}>
        <Input
          value={props.draft()}
          onChange={(e) => props.setDraft(e.value)}
          placeholder="给这位成员单独补充指令…"
          accessibilityLabel={"单独指令 " + props.attemptId()}
          testID={"steer-input-" + props.attemptId()}
          class="text-[11.5px] text-foreground"
          style={{ height: 30 }}
        />
      </View>
      <If when={props.status() !== "takeover"}>
        <Btn
          variant="pill"
          disabled={!props.draft().trim()}
          onPress={() => {
            const text = props.draft().trim();
            if (!text) return;
            props.onSteer(props.attemptId(), text);
            props.setDraft("");
          }}
          testID={"steer-send-" + props.attemptId()}
        >
          <Text class="text-[11px] text-foreground" style={{ fontWeight: 550 }}>发送</Text>
        </Btn>
        <Btn variant="pill" onPress={() => props.onTakeover(props.attemptId())} testID={"takeover-" + props.attemptId()}>
          <Text class="text-[11px] text-foreground">接管</Text>
        </Btn>
      </If>
      <If when={props.status() === "takeover"}>
        <Btn
          variant="primary"
          onPress={() => {
            props.onHandback(props.attemptId(), props.draft().trim() || undefined);
            props.setDraft("");
          }}
          testID={"handback-" + props.attemptId()}
        >
          <Text class="text-[11px] text-primary-foreground" style={{ fontWeight: 550 }}>交还</Text>
        </Btn>
      </If>
    </View>
  );
}
