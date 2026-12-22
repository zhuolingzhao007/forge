import { Text, View } from "nsh";
import type { AppState } from "../../store";
import { relativeTime } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { kindLabel, targetLabel, verdictLabel, verdictTone } from "./labels";

/** Before/after effect of each promotion measured from stored observations. */
export function EffectivenessList(props: { state: AppState }) {
  const s = props.state;
  return (
    <View class="flex-col gap-2">
      <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
        晋升效果 (Effectiveness)
      </Text>
      <If when={s.effectiveness().length === 0}>
        <Text class="text-[12.5px] text-muted-foreground">
          还没有晋升记录。晋升后的候选会在这里对比晋升前后对应浪费的每运行次数，变差会提示回滚。
        </Text>
      </If>
      <Each
        of={s.effectiveness()}
        key={(row) => row.target_kind + ":" + row.target_id + ":" + String(row.promoted_at)}
      >
        {(row) => (
          <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
            <View class="flex-row items-center gap-2">
              <Chip label={targetLabel(row().target_kind)} tone="accent" />
              <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                {row().title}
              </Text>
              <Chip label={verdictLabel(row().verdict)} tone={verdictTone(row().verdict)} />
              <If when={row().rollback_recommended}>
                <Chip label="建议回滚" tone="warning" />
              </If>
            </View>
            <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
              {row().observation_kind
                ? `${kindLabel(row().observation_kind)}：晋升前 ${row().rate_before.toFixed(2)} 次/运行（${row().occurrences_before}/${row().runs_before}） → 晋升后 ${row().rate_after.toFixed(2)} 次/运行（${row().occurrences_after}/${row().runs_after}）` +
                  (row().change_pct !== null && row().change_pct !== undefined
                    ? ` · ${row().change_pct! > 0 ? "+" : ""}${row().change_pct!.toFixed(0)}%`
                    : "")
                : "该晋升没有关联观测类型，暂无前后对照数据"}
            </Text>
            <View class="flex-row items-center gap-2">
              <Text class="text-[11px] text-faint flex-1 truncate">
                晋升于 {relativeTime(row().promoted_at)}
                {row().applied_count > 0 ? ` · 注入 ${row().applied_count} 次` : ""}
                {row().confidence !== null && row().confidence !== undefined
                  ? ` · 置信度 ${Math.round((row().confidence || 0) * 100)}%`
                  : ""}
                {row().status ? ` · ${row().status}` : ""}
                {row().rolled_back_at ? " · 已回滚" : ""}
              </Text>
              <If when={row().rollback_recommended}>
                <Btn
                  variant="pill"
                  disabled={s.evolutionBusy()}
                  onPress={() => void s.rollbackTarget(row().target_kind, row().target_id)}
                  testID={"effect-rollback-" + row().target_id}
                >
                  <Text class="text-[12px]">回滚</Text>
                </Btn>
              </If>
            </View>
          </View>
        )}
      </Each>
    </View>
  );
}
