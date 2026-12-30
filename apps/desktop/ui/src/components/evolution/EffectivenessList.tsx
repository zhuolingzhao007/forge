import { EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { Text, View } from "nsh";
import type { EvolutionState } from "../../state/evolution";
import { experienceStatusLabel } from "../../lib/evolutionPlan";
import { relativeTime } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { kindLabel, targetLabel, verdictLabel, verdictTone } from "./labels";

/** Before/after effect plus real injection-run metrics of promoted targets. */
export function EffectivenessList(props: { state: EvolutionState }) {
  const s = props.state;
  return (
    <View class="flex-col gap-2">
      <View class="flex-col gap-1">
        <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>采纳效果与回滚 ({s.effectiveness().length})</Text>
        <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
          口径：分母是采纳前后时间窗内「产生了观测数据的运行」数（排除未采集/无关运行）。「实际注入运行」统计该经验/技能确实出现在上下文里的运行次数。所有对比都是相关性指标而非严格因果证明（任务难度、模型变化都会影响结果）；采纳后 ≥2 次观测运行才给结论，变差且生效时建议回滚。
        </Text>
      </View>
      <If when={s.effectiveness().length === 0}>
        <Text class="text-[12.5px] text-muted-foreground">还没有采纳记录。采纳提案后这里会自动跟踪实际注入次数与信号变化。</Text>
      </If>
      <Each
        of={s.effectiveness()}
        key={(row) => row.target_kind + ":" + row.target_id + ":" + String(row.promoted_at)}
      >
        {(row, index) => (
          <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
            <SwitchView identity={row().verdict + ":" + String(row().rolled_back_at)} preset={DETAIL_IN} class="flex-row items-center gap-2 flex-wrap">
              <Chip label={targetLabel(row().target_kind)} tone="accent" />
              <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                {row().title}
              </Text>
              <If when={(row().target_kind === "knowledge" || row().target_kind === "skill") && (row().applied_runs_after || 0) === 0 && !row().rolled_back_at}>
                <Chip label="尚未实际注入" tone="warning" />
              </If>
              <Chip label={verdictLabel(row().verdict)} tone={verdictTone(row().verdict)} />
              <If when={row().rollback_recommended}>
                <Chip label="建议回滚" tone="warning" />
              </If>
            </SwitchView>
            <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
              {row().observation_kind
                ? `${kindLabel(row().observation_kind)}：采纳前 ${row().rate_before.toFixed(2)} 次/观测运行（${row().occurrences_before}/${row().runs_before}） → 采纳后 ${row().rate_after.toFixed(2)} 次/观测运行（${row().occurrences_after}/${row().runs_after}）` +
                  (row().change_pct !== null && row().change_pct !== undefined
                    ? ` · ${row().change_pct! > 0 ? "+" : ""}${row().change_pct!.toFixed(0)}%`
                    : "")
                : "该目标不关联特定信号类型，展示实际注入次数与运行观测"}
            </Text>
            <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
              {(row().target_kind === "knowledge" || row().target_kind === "skill")
                ? `实际进入上下文：${row().applied_runs_after || 0} 次采纳后运行${row().applied_rate_after !== null && row().applied_rate_after !== undefined ? `（这些运行中信号均值 ${row().applied_rate_after!.toFixed(2)}）` : ""}`
                : `生效记录注入事件 ${row().applied_count} 次`}
            </Text>
            <View class="flex-row items-center gap-2">
              <Text class="text-[11px] text-faint flex-1 truncate">
                采纳于 {relativeTime(row().promoted_at)}
                {experienceStatusLabel(row().status) ? ` · ${experienceStatusLabel(row().status)}` : ""}
                {row().rolled_back_at ? " · 已回滚" : ""}
              </Text>
              <If when={row().rollback_recommended && !row().rolled_back_at}>
                <Btn
                  variant="pill"
                  disabled={s.evolutionBusy()}
                  onPress={() => void s.rollbackTarget(row().target_kind, row().target_id)}
                  testID={"effect-rollback-" + row().target_id}
                >
                  <Text class="text-[12px]">一键回滚</Text>
                </Btn>
              </If>
            </View>
          </EntryView>
        )}
      </Each>
    </View>
  );
}
