import { Scroll, Text, View } from "nsh";
import { Badge, Card, CardContent, CardDescription, CardHeader, CardTitle } from "nsh-shadcn";
import type { AppState } from "../store";

function Metric(props: { value: string; label: string }) {
  return (
    <View class="flex-1 flex-col gap-0.5 rounded-md border border-border bg-background p-2">
      <Text class="text-sm font-semibold text-foreground">{props.value}</Text>
      <Text class="text-xs text-muted-foreground">{props.label}</Text>
    </View>
  );
}

export function Inspector(props: { state: AppState }) {
  const s = props.state;
  const report = () => s.report();
  return (
    <Card style={{ width: 320, flexShrink: 0, minHeight: 0 }} class="flex-col">
      <CardHeader>
        <View class="flex-row items-center gap-2">
          <CardTitle title="运行检查器" />
          <Badge label={s.runMeta()?.status || (s.busy() ? "运行中" : "空闲")} variant="secondary" />
        </View>
        <CardDescription description={s.selectedRun() ? `Run ${s.selectedRun()!.slice(0, 8)}` : "尚未选择运行"} />
      </CardHeader>
      <CardContent style={{ flex: 1, minHeight: 0, padding: 12 }} class="flex-col gap-3">
        <Scroll class="flex-1" style={{ minHeight: 0 }}>
          <View class="flex-col gap-3">
            <View class="flex-col gap-1.5">
              <Text class="text-xs font-semibold text-muted-foreground">执行步骤</Text>
              <Text class="text-xs text-foreground">{s.runMeta() ? `策略 ${s.runMeta()!.strategy} · 状态 ${s.runMeta()!.status}` : "暂无运行"}</Text>
              <Text class="text-xs text-muted-foreground">{s.busy() ? "Agent 正在执行，工具调用会实时显示在左侧对话中" : "等待任务"}</Text>
            </View>

            <View class="flex-col gap-1.5">
              <Text class="text-xs font-semibold text-muted-foreground">修改文件</Text>
              <If when={s.files().length === 0}>
                <Text class="text-xs text-muted-foreground">暂无修改</Text>
              </If>
              <Each of={s.files()} key={(f) => f.path}>
                {(f) => (
                  <View class="flex-row items-center gap-2">
                    <Badge label={f().tool === "write_file" ? "A" : "M"} variant="secondary" />
                    <Text class="text-xs text-foreground">{f().path}</Text>
                  </View>
                )}
              </Each>
            </View>

            <View class="flex-col gap-1.5">
              <Text class="text-xs font-semibold text-muted-foreground">度量与成本</Text>
              <View class="flex-row gap-2">
                <Metric value={report() ? `${report()!.wall_time_ms}ms` : "—"} label="实际耗时" />
                <Metric value={report() ? `${report()!.tool_calls}` : "—"} label="工具调用" />
              </View>
              <View class="flex-row gap-2">
                <Metric value={report() ? `${report()!.span_count}` : "—"} label="Spans" />
                <Metric value={report() ? `${report()!.files_changed}` : "—"} label="修改文件" />
              </View>
            </View>

            <View class="flex-col gap-1.5">
              <Text class="text-xs font-semibold text-muted-foreground">验证</Text>
              <If when={!report() || report()!.verification_outcomes.length === 0}>
                <Text class="text-xs text-muted-foreground">暂无验证结果</Text>
              </If>
              <View class="flex-row flex-wrap gap-1.5">
                <Each of={report()?.verification_outcomes || []} key="index">
                  {(item) => <Badge label={item()} variant="secondary" />}
                </Each>
              </View>
            </View>

            <View class="flex-col gap-1.5">
              <Text class="text-xs font-semibold text-muted-foreground">事件与诊断</Text>
              <If when={s.events().length === 0}>
                <Text class="text-xs text-muted-foreground">暂无事件</Text>
              </If>
              <Each of={s.events()} key={(e) => String(e.seq)}>
                {(e) => <Text class="text-xs text-muted-foreground">#{e().seq} {e().type}</Text>}
              </Each>
            </View>
          </View>
        </Scroll>
      </CardContent>
    </Card>
  );
}
