import { computed, Text, View } from "nsh";
import type { AppState } from "../../store";
import { formatDuration, formatTokens } from "../../ui/format";
import { Chip } from "../../ui/primitives";
import { PanelSection, RightPanel } from "./RightPanel";

/** Cost right panel: per-request details and output breakdown of the selected run. */
export function CostRunPanel(props: { state: AppState }) {
  const s = props.state;
  const obs = computed(() => s.observability());
  const selectedRun = computed(() => {
    const current = obs();
    if (!current) return null;
    return current.runs.find((run) => run.runId === current.selectedRunId) || null;
  });
  const requests = computed(() => (obs() ? obs()!.requests : []));
  return (
    <RightPanel
      testID="right-panel-cost"
      title="运行明细"
      subtitle={() => (selectedRun() ? selectedRun()!.request : "未选择运行")}
      onClose={() => s.toggleRightPanel("cost")}
    >
      <If when={selectedRun() === null}>
        <View class="flex-col items-center gap-1.5 px-4 py-8">
          <Text class="text-[12px] text-muted-foreground text-center" style={{ lineHeight: 19 }}>
            在左侧选择一条运行，查看输出构成与按请求明细。
          </Text>
        </View>
      </If>
      <If when={selectedRun() !== null}>
        <View class="flex-col">
          <View class="flex-col gap-1.5 px-3.5 py-3">
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600, lineHeight: 18 }}>
              {selectedRun()!.request}
            </Text>
            <Text class="text-[11px] text-faint truncate">
              {selectedRun()!.model || "未知模型"}
              {selectedRun()!.agentId ? " · " + selectedRun()!.agentId : ""}
            </Text>
            <View class="flex-row items-center gap-1.5 flex-wrap">
              <Text class="text-[11px] text-faint">输出构成</Text>
              <Chip label={`工具 ${formatTokens(selectedRun()!.outputBreakdown.toolCallTokens)}`} />
              <Chip label={`代码 ${formatTokens(selectedRun()!.outputBreakdown.codeTokens)}`} />
              <Chip label={`说明 ${formatTokens(selectedRun()!.outputBreakdown.explanationTokens)}`} />
              <Chip label={`其他 ${formatTokens(selectedRun()!.outputBreakdown.otherTokens)}`} />
              <Chip label={`输出 ${formatTokens(selectedRun()!.outputTokens)}`} />
              <Chip label={`推理耗时 ${formatDuration(selectedRun()!.modelInferenceWallMs)}`} />
            </View>
          </View>

          <PanelSection title="按请求明细" extra={() => String(requests().length)}>
            <If when={requests().length === 0}>
              <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                这条运行还没有按请求记录（旧运行，或模型没有返回 usage）。
              </Text>
            </If>
            <Each of={requests()} key="index">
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
          </PanelSection>
        </View>
      </If>
    </RightPanel>
  );
}
