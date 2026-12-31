import { EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { Text, View } from "nsh";
import type { EvolutionState } from "../../state/evolution";
import { experienceStatusLabel } from "../../lib/evolutionPlan";
import { relativeTime } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { kindLabel, targetLabel, verdictLabel, verdictTone } from "./labels";
import { t } from "../../i18n";

/** Before/after effect plus real injection-run metrics of promoted targets. */
export function EffectivenessList(props: { state: EvolutionState }) {
  const s = props.state;
  return (
    <View class="flex-col gap-2">
      <View class="flex-col gap-1">
        <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t("evolution.adoptionImpact", { count: s.effectiveness().length })}</Text>
        <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
          {t("evolution.metricsMethodologyNote")}
        </Text>
      </View>
      <If when={s.effectiveness().length === 0}>
        <Text class="text-[12.5px] text-muted-foreground">{t("evolution.noAdoptionsDesc")}</Text>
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
                <Chip label={t("status.notInjectedYet")} tone="warning" />
              </If>
              <Chip label={verdictLabel(row().verdict)} tone={verdictTone(row().verdict)} />
              <If when={row().rollback_recommended}>
                <Chip label={t("evolution.rollbackRecommended")} tone="warning" />
              </If>
            </SwitchView>
            <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
              {row().observation_kind
                ? t("evolution.adoptionCompare", { kind: kindLabel(row().observation_kind), before: row().rate_before.toFixed(2), occBefore: row().occurrences_before, runsBefore: row().runs_before, after: row().rate_after.toFixed(2), occAfter: row().occurrences_after, runsAfter: row().runs_after }) +
                  (row().change_pct !== null && row().change_pct !== undefined
                    ? ` · ${row().change_pct! > 0 ? "+" : ""}${row().change_pct!.toFixed(0)}%`
                    : "")
                : t("evolution.targetSignalNote")}
            </Text>
            <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
              {(row().target_kind === "knowledge" || row().target_kind === "skill")
                ? t("evolution.contextInjectionStat", { n: row().applied_runs_after || 0 }) +
                  (row().applied_rate_after !== null && row().applied_rate_after !== undefined
                    ? t("evolution.meanSignalInRuns", { rate: row().applied_rate_after!.toFixed(2) })
                    : "")
                : t("evolution.injectionEvents", { n: row().applied_count })}
            </Text>
            <View class="flex-row items-center gap-2">
              <Text class="text-[11px] text-faint flex-1 truncate">
                {t("evolution.adoptedAt", { time: relativeTime(row().promoted_at) })}
                {experienceStatusLabel(row().status) ? ` · ${experienceStatusLabel(row().status)}` : ""}
                {row().rolled_back_at ? " · " + t("status.rolledBack") : ""}
              </Text>
              <If when={row().rollback_recommended && !row().rolled_back_at}>
                <Btn
                  variant="pill"
                  disabled={s.evolutionBusy()}
                  onPress={() => void s.rollbackTarget(row().target_kind, row().target_id)}
                  testID={"effect-rollback-" + row().target_id}
                >
                  <Text class="text-[12px]">{t("action.rollbackShort")}</Text>
                </Btn>
              </If>
            </View>
          </EntryView>
        )}
      </Each>
    </View>
  );
}
