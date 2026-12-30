import { EntryView, SwitchView } from "../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../ui/motion";
import { signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import { Button } from "../ui/shadcn";
import { COLOR_MOTION_CLASS } from "../ui/motion";
import type { AppState } from "../store";
import type { ObservabilityRun } from "../types";
import { formatCost, formatDuration, formatTokens, relativeTime } from "../ui/format";
import { Btn, Chip, StatusDot } from "../ui/primitives";
import { InlineNotice, SettingsPage } from "./settings/parts";

function MetricCard(props: { value: () => string; label: string; hint?: () => string }) {
  return (
    <EntryView preset={CARD_IN} class="flex-1 flex-col gap-[1px] rounded-[9px] border border-border bg-surface px-3 py-2.5" style={{ minWidth: 0 }}>
      <Text class="text-[15px] text-foreground" style={{ fontWeight: 650 }}>{props.value()}</Text>
      <Text class="text-[11px] text-muted-foreground">{props.label}</Text>
      <If when={!!props.hint}>
        <Text class="text-[10.5px] text-faint truncate">{props.hint ? props.hint() : ""}</Text>
      </If>
    </EntryView>
  );
}

function pct(rate: number): string {
  return `${(Math.max(0, rate) * 100).toFixed(1)}%`;
}

/** Cost & usage settings section: aggregate metrics plus inline per-run request details. */
export function CostView(props: { state: AppState }) {
  const s = props.state;
  // undefined = follow server-selected run (e.g. TaskCockpit cost jump); null = user collapsed; string = explicit run.
  const selection = signal<string | null | undefined>(undefined);
  const obs = () => s.observability();
  const summary = () => obs()!.summary;
  const runs = () => (obs() ? obs()!.runs : []);
  const expandedRunId = () => {
    const v = selection();
    return v === undefined ? (obs()?.selectedRunId ?? null) : v;
  };
  const expandedRun = (): ObservabilityRun | null => {
    const id = expandedRunId();
    if (!id) return null;
    return runs().find((r) => r.runId === id) || null;
  };

  return (
    <SettingsPage
      title="用量与成本"
      description="Token · 缓存 · 耗时 · 浪费指标 · 按请求明细"
    >
      <InlineNotice message={() => s.notice()} />
      <View class="flex-col gap-3.5">
        <View class="flex-row items-center justify-between gap-2">
          <Text class="text-[11.5px] text-muted-foreground">
            {s.observabilityBusy() ? "正在刷新…" : "数据来自本地运行观测记录"}
          </Text>
          <Btn
            variant="pill"
            disabled={s.observabilityBusy()}
            onPress={() => void s.refreshObservability()}
            testID="observability-refresh"
          >
            <Icon name="refresh-cw" size={12} />
            <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>刷新</Text>
          </Btn>
        </View>

        <If when={!obs()}>
          <SwitchView identity={s.observabilityBusy() ? "loading" : "empty"} preset={DETAIL_IN} class="flex-col items-center gap-2 py-8">
            <View class="text-faint"><Icon name="cpu" size={28} /></View>
            <Text class="text-[12.5px] text-muted-foreground">
              {s.observabilityBusy() ? "正在汇总运行数据…" : "还没有可观测数据。"}
            </Text>
          </SwitchView>
        </If>
        <If when={!!obs()}>
          <View class="flex-col gap-2">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>总览 · 最近 {summary().runs} 次运行</Text>
            <View class="flex-row gap-2">
              <MetricCard value={() => formatCost(summary().costUsd)} label="总费用" />
              <MetricCard
                value={() => formatTokens(summary().totalTokens)}
                label="总 Tokens"
                hint={() => `输入 ${formatTokens(summary().inputTokens)} · 输出 ${formatTokens(summary().outputTokens)} · 缓存读 ${formatTokens(summary().cacheReadTokens)}`}
              />
              <MetricCard
                value={() => pct(summary().cacheHitRate)}
                label="缓存命中率"
                hint={() => `缓存写 ${formatTokens(summary().cacheWriteTokens)} · 推理 ${formatTokens(summary().reasoningTokens)}`}
              />
              <MetricCard
                value={() => String(summary().modelRequests)}
                label="模型请求"
                hint={() => `模型耗时 ${formatDuration(summary().modelInferenceWallMs)}`}
              />
            </View>
            <View class="flex-row gap-2">
              <MetricCard
                value={() => String(summary().toolCalls)}
                label="工具调用"
                hint={() => `失败 ${summary().failedToolCalls} · 改动文件 ${summary().filesChanged}`}
              />
              <MetricCard value={() => String(summary().duplicateFileReads)} label="重复读取" hint={() => "相同文件/哈希重复读取"} />
              <MetricCard value={() => String(summary().duplicateCommands)} label="重复命令" hint={() => "相同参数命令重复执行"} />
              <MetricCard
                value={() => String(summary().editConflicts)}
                label="编辑冲突"
                hint={() => `资源等待 ${formatDuration(summary().resourceWaitMs)}`}
              />
            </View>
          </View>

          <View class="flex-col gap-2">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>最近运行（点击展开按请求明细）</Text>
            <If when={runs().length === 0}>
              <Text class="text-[12.5px] text-muted-foreground">还没有运行记录。</Text>
            </If>
            <Each of={runs()} key={(run) => run.runId}>
              {(run, index) => (
                <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col gap-2">
                  <Button variant="ghost"
                    class={
                      "h-auto w-full flex-col items-stretch justify-start gap-1 rounded-[9px] border px-3 py-2.5 text-left whitespace-normal active:scale-100 " + COLOR_MOTION_CLASS + " " +
                      (expandedRunId() === run().runId ? "border-primary bg-accent-weak hover:bg-accent-weak" : "border-border bg-surface hover:bg-surface-2")
                    }
                    role="button"
                    accessibilityLabel={`查看请求明细 ${run().request}`}
                    onPress={() => {
                      selection.set(run().runId);
                      void s.loadObservability(run().runId);
                    }}
                    testID={"obs-run-" + run().runId}
                  >
                    <View class="flex-row items-center gap-2">
                      <StatusDot status={run().status} />
                      <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                        {run().request}
                      </Text>
                      <Text class="font-mono text-[11.5px] text-foreground" style={{ flexShrink: 0 }}>{formatCost(run().costUsd)}</Text>
                    </View>
                    <View class="flex-row items-center gap-1.5 flex-wrap">
                      <Chip label={run().project} />
                      <Chip label={`${formatTokens(run().inputTokens + run().outputTokens)} tok`} />
                      <Chip label={`缓存 ${pct(run().cacheHitRate)}`} tone={run().cacheHitRate >= 0.5 ? "success" : "default"} />
                      <Chip label={`${run().modelRequests} 请求`} />
                      <Chip label={`耗时 ${formatDuration(run().wallMs)}`} />
                      <If when={run().duplicateFileReads > 0}>
                        <Chip label={`重复读 ${run().duplicateFileReads}`} tone="warning" />
                      </If>
                      <If when={run().duplicateCommands > 0}>
                        <Chip label={`重复命令 ${run().duplicateCommands}`} tone="warning" />
                      </If>
                      <If when={run().failedToolCalls > 0}>
                        <Chip label={`失败工具 ${run().failedToolCalls}`} tone="danger" />
                      </If>
                      <If when={run().editConflicts > 0}>
                        <Chip label={`冲突 ${run().editConflicts}`} tone="danger" />
                      </If>
                      <View class="flex-1" />
                      <Text class="text-[10.5px] text-faint">{relativeTime(run().updatedAt)}</Text>
                    </View>
                    <Text class="text-[11px] text-faint truncate">
                      {run().model || "未知模型"}{run().agentId ? " · " + run().agentId : ""}
                    </Text>
                  </Button>

                  <If when={expandedRunId() === run().runId}>
                    <EntryView preset={DETAIL_IN} class="flex-col"><SwitchView identity={(expandedRunId() || "none") + ":" + (expandedRun() === null ? "loading" : "ready")} preset={DETAIL_IN} class="flex-col gap-2.5 rounded-[9px] border border-border bg-surface px-3 py-2.5" testID="cost-inline-detail">
                      <View class="flex-row items-center gap-2">
                        <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>运行明细</Text>
                        <View class="flex-1" />
                        <Btn variant="pill" style={{ height: 24 }} onPress={() => selection.set(null)} testID="cost-detail-close">
                          <Text class="text-[11px] text-muted-foreground">收起</Text>
                        </Btn>
                      </View>
                      <If when={expandedRun() === null}>
                        <Text class="text-[12px] text-muted-foreground">正在读取运行明细…</Text>
                      </If>
                      <If when={expandedRun() !== null}>
                        <View class="flex-col gap-1.5">
                          <Text class="text-[11px] text-faint truncate">
                            {expandedRun()!.model || "未知模型"}{expandedRun()!.agentId ? " · " + expandedRun()!.agentId : ""}
                          </Text>
                          <View class="flex-row items-center gap-1.5 flex-wrap">
                            <Text class="text-[11px] text-faint">输出构成</Text>
                            <Chip label={`工具 ${formatTokens(expandedRun()!.outputBreakdown.toolCallTokens)}`} />
                            <Chip label={`代码 ${formatTokens(expandedRun()!.outputBreakdown.codeTokens)}`} />
                            <Chip label={`说明 ${formatTokens(expandedRun()!.outputBreakdown.explanationTokens)}`} />
                            <Chip label={`其他 ${formatTokens(expandedRun()!.outputBreakdown.otherTokens)}`} />
                            <Chip label={`输出 ${formatTokens(expandedRun()!.outputTokens)}`} />
                            <Chip label={`推理耗时 ${formatDuration(expandedRun()!.modelInferenceWallMs)}`} />
                          </View>
                        </View>
                        <View class="flex-col gap-1.5 border-t border-border pt-2">
                          <Text class="text-[11.5px] text-muted-foreground" style={{ fontWeight: 600 }}>
                            按请求明细 · {(obs()?.requests || []).length}
                          </Text>
                          <If when={(obs()?.requests || []).length === 0}>
                            <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                              {s.observabilityBusy() ? "正在加载请求明细…" : "这条运行还没有按请求记录（旧运行，或模型没有返回 usage）。"}
                            </Text>
                          </If>
                          <Each of={obs()?.requests || []} key="index">
                            {(req) => (
                              <View class="flex-col gap-1 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2 mb-1.5">
                                <View class="flex-row items-center gap-2">
                                  <Text class="font-mono text-[11px] text-faint truncate" style={{ maxWidth: 110 }}>
                                    {req().requestId || "-"}
                                  </Text>
                                  <Text class="text-[11.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                                    {req().model || "unknown model"}
                                  </Text>
                                  <Text class="font-mono text-[11.5px] text-foreground">{formatDuration(req().totalMs)}</Text>
                                </View>
                                <View class="flex-row items-center gap-1.5 flex-wrap">
                                  <Chip label={`入 ${formatTokens(req().inputTokens || 0)}`} />
                                  <Chip label={`出 ${formatTokens(req().outputTokens || 0)}`} />
                                  <Chip
                                    label={`缓存读 ${formatTokens(req().cacheReadTokens || 0)}`}
                                    tone={(req().cacheReadTokens || 0) > 0 ? "success" : "default"}
                                  />
                                  <Chip label={`缓存写 ${formatTokens(req().cacheWriteTokens || 0)}`} />
                                  <If when={(req().reasoningTokens || 0) > 0}>
                                    <Chip label={`思考 ${formatTokens(req().reasoningTokens || 0)}`} />
                                  </If>
                                  <If when={req().firstTokenMs !== null}>
                                    <Chip label={`首字 ${formatDuration(req().firstTokenMs || 0)}`} />
                                  </If>
                                  <Chip label={`工具 ${req().toolCallCount ?? 0}`} />
                                  <If when={!!req().stopReason}>
                                    <Chip label={req().stopReason || ""} />
                                  </If>
                                </View>
                              </View>
                            )}
                          </Each>
                        </View>
                      </If>
                    </SwitchView></EntryView>
                  </If>
                </EntryView>
              )}
            </Each>
          </View>
        </If>
      </View>
    </SettingsPage>
  );
}
