import { EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { StoreCore } from "../../state/core";
import type { EvolutionState } from "../../state/evolution";
import { relativeTime } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import {
  insightAreaLabel,
  insightPriorityLabel,
  insightPriorityTone,
  targetLabel,
} from "./labels";

/** Evolution Center panel: AI analysis over historical runs and missions. */
export function InsightsPanel(props: { state: EvolutionState & Pick<StoreCore, "project"> }) {
  const s = props.state;
  const result = () => s.evolutionInsights();
  const appliedId = (index: number): string => s.evolutionInsightsApplied()[index] || "";
  const rows = () =>
    (result()?.findings || []).map((finding, index) => ({ finding, index }));
  const pendingCount = () => rows().filter((row) => !appliedId(row.index)).length;

  return (
    <SwitchView identity={s.evolutionInsightsBusy() ? "loading" : result() ? String(result()!.generatedAt) : "empty"} preset={DETAIL_IN}
      class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3"
      testID="evolution-insights"
    >
      <View class="flex-row items-center gap-2">
        <View class="text-accent">
          <Icon name="sparkles" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>
          AI 分析历史任务
        </Text>
        <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
          汇总最近运行的耗时、成本、重复读、失败工具、验证结果与 Mission 任务，由模型给出性能与流程优化建议；生成的是待审提案，采纳后才会更新 Forge。
        </Text>
        <If when={!!result()}>
          <Btn variant="pill" onPress={() => s.clearEvolutionInsights()} testID="evolution-insights-clear">
            <Text class="text-[11.5px] text-foreground">清除</Text>
          </Btn>
        </If>
        <If when={!!result() && pendingCount() > 0}>
          <Btn
            variant="pill"
            disabled={s.evolutionInsightsBusy()}
            onPress={() => void s.applyAllEvolutionInsights()}
            testID="evolution-insights-apply-all"
          >
            <Text class="text-[11.5px] text-foreground">
              全部生成待审提案 ({pendingCount()})
            </Text>
          </Btn>
        </If>
        <Btn
          variant="primary"
          disabled={s.evolutionInsightsBusy()}
          onPress={() => void s.analyzeEvolutionInsights()}
          testID="evolution-insights-analyze"
        >
          <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
            {s.evolutionInsightsBusy() ? "分析中…" : result() ? "重新分析" : "分析历史任务"}
          </Text>
        </Btn>
      </View>

      <View class="flex-row items-center gap-1.5 flex-wrap">
        <Text class="text-[11px] text-muted-foreground">分析范围</Text>
        <Btn
          variant="pill"
          style={{ height: 24 }}
          active={s.insightsScope() === "project" && !!s.project()}
          disabled={!s.project() || s.evolutionInsightsBusy()}
          onPress={() => s.setInsightsScope("project")}
          testID="insights-scope-project"
        >
          <Text class="text-[11px]">{s.project() ? `本项目（${s.project()!.name}）` : "本项目（未选择）"}</Text>
        </Btn>
        <Btn
          variant="pill"
          style={{ height: 24 }}
          active={s.insightsScope() === "global" || !s.project()}
          disabled={s.evolutionInsightsBusy()}
          onPress={() => s.setInsightsScope("global")}
          testID="insights-scope-global"
        >
          <Text class="text-[11px]">全部项目</Text>
        </Btn>
        <Text class="text-[11px] text-faint">
          {s.insightsScope() === "project" && s.project()
            ? "只汇总本项目的运行与 Mission；切换范围后点「分析/重新分析」生效"
            : "跨项目汇总所有运行；切换范围后点「分析/重新分析」生效"}
        </Text>
      </View>

      <If when={s.evolutionInsightsBusy() && !result()}>
        <Text class="text-[11.5px] text-muted-foreground">
          AI 正在读取历史任务数据并整理建议（可能需要几十秒）…
        </Text>
      </If>

      <If when={!!result()}>
        <View class="flex-col gap-2">
          <Text class="text-[11px] text-faint">
            已分析 {result()!.analyzed.runs} 个运行 · {result()!.analyzed.missions} 个 Mission ·{" "}
            {result()!.analyzed.observations} 类观测
            {result()!.analyzed.scope
              ? ` · 范围：${result()!.analyzed.scope === "project" ? "本项目" : "全部项目"}`
              : ""}
            {result()!.generatedAt > 0 ? " · " + relativeTime(result()!.generatedAt) : ""}
            {result()!.analyzed.truncated ? " · 数据已截断" : ""}
          </Text>
          <View class="rounded-[8px] border border-border bg-background px-2.5 py-2">
            <Text class="text-[12px] text-foreground" style={{ lineHeight: 18 }}>
              {result()!.summary}
            </Text>
          </View>
          <If when={result()!.findings.length === 0}>
            <Text class="text-[11.5px] text-muted-foreground">
              模型没有给出具体建议；可以再试一次或先积累更多运行记录。
            </Text>
          </If>
          <Each of={rows()} key={(row) => String(row.index)}>
            {(row, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25}
                class="flex-col gap-1.5 rounded-[8px] border border-border bg-background px-2.5 py-2"
                testID={"insight-card-" + row().index}
              >
                <View class="flex-row items-center gap-1.5 flex-wrap">
                  <Chip
                    label={insightPriorityLabel(row().finding.priority)}
                    tone={insightPriorityTone(row().finding.priority)}
                  />
                  <Chip label={insightAreaLabel(row().finding.area)} tone="accent" />
                  <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>
                    {row().finding.title}
                  </Text>
                  <Text class="text-[11px] text-faint">
                    将生成：{targetLabel(row().finding.targetKind)}
                  </Text>
                </View>
                <If when={row().finding.evidence !== ""}>
                  <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
                    证据：{row().finding.evidence}
                  </Text>
                </If>
                <If when={row().finding.suggestion !== ""}>
                  <Text class="text-[12px] text-foreground" style={{ lineHeight: 18 }}>
                    建议：{row().finding.suggestion}
                  </Text>
                </If>
                <View class="flex-row items-center gap-1.5">
                  <If when={appliedId(row().index) === ""}>
                    <If when={row().finding.targetKind === "team"}>
                      <Text class="text-[11px] text-faint">作用域：全局（团队策略）</Text>
                    </If>
                    <If when={row().finding.targetKind !== "team"}>
                      <View class="flex-row items-center gap-1">
                        <Btn
                          variant="pill"
                          style={{ height: 24 }}
                          active={s.insightScopeModeOf(row().index) === "project"}
                          disabled={!s.project() || s.evolutionInsightsBusy()}
                          onPress={() => s.setInsightScope(row().index, "project")}
                          testID={"insight-scope-project-" + row().index}
                        >
                          <Text class="text-[11px]">本项目</Text>
                        </Btn>
                        <Btn
                          variant="pill"
                          style={{ height: 24 }}
                          active={s.insightScopeModeOf(row().index) === "global"}
                          disabled={s.evolutionInsightsBusy()}
                          onPress={() => s.setInsightScope(row().index, "global")}
                          testID={"insight-scope-global-" + row().index}
                        >
                          <Text class="text-[11px]">全局</Text>
                        </Btn>
                      </View>
                    </If>
                  </If>
                  <If when={appliedId(row().index) === ""}>
                    <Btn
                      variant="pill"
                      disabled={s.evolutionInsightsBusy()}
                      onPress={() => void s.applyEvolutionInsight(row().index)}
                      testID={"insight-apply-" + row().index}
                    >
                      <Text class="text-[11.5px] text-foreground">生成待审提案</Text>
                    </Btn>
                  </If>
                  <If when={appliedId(row().index) !== ""}>
                    <Chip label="已生成待审提案" tone="success" />
                    <Text class="text-[11px] text-faint font-mono truncate">
                      {appliedId(row().index).slice(0, 8)}
                    </Text>
                  </If>
                </View>
              </EntryView>
            )}
          </Each>
        </View>
      </If>
    </SwitchView>
  );
}
