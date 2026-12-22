import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { ObservabilityRun } from "../types";
import { formatCost, formatDuration, formatTokens, relativeTime } from "../ui/format";
import { NoticeBar, PageHeader, PageScroll, PageView } from "../ui/page";
import { Btn, Chip, IconBtn, StatusDot } from "../ui/primitives";

function MetricCard(props: { value: () => string; label: string; hint?: () => string }) {
  return (
    <View class="flex-1 flex-col gap-[1px] rounded-[9px] border border-border bg-surface px-3 py-2.5" style={{ minWidth: 0 }}>
      <Text class="text-[15px] text-foreground" style={{ fontWeight: 650 }}>{props.value()}</Text>
      <Text class="text-[11px] text-muted-foreground">{props.label}</Text>
      <If when={!!props.hint}>
        <Text class="text-[10.5px] text-faint truncate">{props.hint ? props.hint() : ""}</Text>
      </If>
    </View>
  );
}

function pct(rate: number): string {
  return `${(Math.max(0, rate) * 100).toFixed(1)}%`;
}

/** Cost & observability page: aggregate token/cache/cost/waste metrics and selected-run request spans. */
export function CostView(props: { state: AppState }) {
  const s = props.state;
  const obs = () => s.observability();
  const summary = () => obs()!.summary;
  const runs = () => (obs() ? obs()!.runs : []);
  const selectedRun = (): ObservabilityRun | null => {
    const o = obs();
    if (!o) return null;
    return o.runs.find((r) => r.runId === o.selectedRunId) || null;
  };

  return (
    <PageView>
      <PageHeader title="成本与可观测" sub="Token · 缓存 · 耗时 · 浪费指标 · 按请求明细">
        <View class="flex-1" />
        <Btn variant="pill" disabled={s.observabilityBusy()} onPress={() => void s.loadObservability(selectedRun()?.runId)} testID="observability-refresh">
          <Icon name="refresh-cw" size={12} />
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>刷新</Text>
        </Btn>
        <IconBtn
          name="panel-right"
          label="收起/展开运行明细"
          size={15}
          onPress={() => s.toggleRightPanel("cost")}
          testID="toggle-right-panel-cost"
        />
      </PageHeader>
      <NoticeBar message={() => s.notice()} />
      <PageScroll maxWidth={980} gap={14}>
        <If when={!obs()}>
          <View class="flex-col items-center gap-2 pt-10">
            <View class="text-faint"><Icon name="cpu" size={28} /></View>
            <Text class="text-[12.5px] text-muted-foreground">
              {s.observabilityBusy() ? "正在汇总运行数据…" : "还没有可观测数据。"}
            </Text>
          </View>
        </If>
        <If when={!!obs()}>
          <View class="flex-col gap-2">
            <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>总览 · 最近 {summary().runs} 次运行</Text>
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
            <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>最近运行（点击查看按请求明细）</Text>
            <If when={runs().length === 0}>
              <Text class="text-[12.5px] text-muted-foreground">还没有运行记录。</Text>
            </If>
            <Each of={runs()} key={(run) => run.runId}>
              {(run) => (
                <View
                  class={
                    "flex-col gap-1 rounded-[9px] border px-3 py-2.5 transition duration-150 " +
                    (obs()?.selectedRunId === run().runId ? "border-primary bg-accent-weak" : "border-border bg-surface hover:bg-surface-2")
                  }
                  role="button"
                  accessibilityLabel={`查看请求明细 ${run().request}`}
                  onPress={() => void s.loadObservability(run().runId)}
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
                </View>
              )}
            </Each>
          </View>

        </If>
      </PageScroll>
    </PageView>
  );
}
