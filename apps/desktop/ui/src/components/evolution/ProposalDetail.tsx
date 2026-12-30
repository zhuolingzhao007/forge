import { EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { computed, Text, View } from "nsh";
import type { JSX } from "nsh";
import type { EvolutionState } from "../../state/evolution";
import { relativeTime } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import {
  kindLabel,
  statusLabel,
  statusTone,
  targetLabel,
  verdictLabel,
  verdictTone,
} from "./labels";
import { generatedLabel, proposalBody, proposalTitle } from "./model";

function DetailSection(props: { title: string; extra?: () => string; children?: JSX.Element }) {
  return (
    <View class="flex-col gap-1.5">
      <View class="flex-row items-center gap-1.5">
        <Text class="text-[11.5px] text-muted-foreground" style={{ fontWeight: 600 }}>
          {props.title}
        </Text>
        <If when={!!props.extra}>
          <Text class="text-[11px] text-faint">{props.extra ? props.extra() : ""}</Text>
        </If>
      </View>
      {props.children}
    </View>
  );
}

/** Inline proposal detail (full draft, experiment evidence, effectiveness and metadata) for Settings. */
export function ProposalDetailContent(props: { state: EvolutionState; onClose?: () => void }) {
  const s = props.state;
  const selected = computed(() => s.proposals().find((p) => p.id === s.evolutionSelectedId()) || null);
  const experiments = computed(() =>
    selected() ? s.experiments().filter((exp) => exp.proposal_id === selected()!.id) : [],
  );
  const samplesFor = (experimentId: string) => s.experimentSamples()[experimentId] || [];
  const effectiveness = computed(() => {
    const p = selected();
    if (!p) return null;
    const autoKey = p.proposed_change?.auto_key || "";
    return (
      s.effectiveness().find(
        (row) =>
          row.target_kind === p.target_kind &&
          (row.target_id === p.target_id || (autoKey !== "" && row.observation_kind === autoKey)),
      ) || null
    );
  });
  const promotions = computed(() => {
    const p = selected();
    if (!p) return [];
    const autoKey = p.proposed_change?.auto_key || "";
    return s.promotions().filter((promo) => {
      if (promo.target_kind !== p.target_kind) return false;
      if (p.target_id && promo.target_id === p.target_id) return true;
      return autoKey !== "" && promo.evidence_json?.observation_kind === autoKey;
    });
  });

  return (
    <If when={selected() !== null}>
      <SwitchView identity={selected()!.id + ":" + selected()!.status} preset={DETAIL_IN} class="flex-col gap-3 rounded-[8px] border border-border bg-surface px-3 py-2.5" testID="evolution-inline-detail">
        <View class="flex-row items-center gap-2">
          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>提案详情</Text>
          <Chip label={targetLabel(selected()!.target_kind)} tone="accent" />
          <Chip label={statusLabel(selected()!.status)} tone={statusTone(selected()!.status)} />
          <View class="flex-1" />
          <If when={!!props.onClose}>
            <Btn variant="pill" style={{ height: 24 }} onPress={() => props.onClose && props.onClose()} testID="evolution-detail-close">
              <Text class="text-[11px] text-muted-foreground">收起</Text>
            </Btn>
          </If>
        </View>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600, lineHeight: 19 }}>
          {proposalTitle(selected()!)}
        </Text>
        <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
          {selected()!.hypothesis}
        </Text>

        <DetailSection title="提案内容">
          <View class="rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
            <Text class="font-mono text-[11.5px] text-foreground" style={{ lineHeight: 17 }}>
              {proposalBody(selected()!)}
            </Text>
          </View>
        </DetailSection>

        <DetailSection title="实验证据" extra={() => String(experiments().length)}>
          <If when={experiments().length === 0}>
            <Text class="text-[11.5px] text-muted-foreground">
              还没有实验。可在候选卡片新建实验并记录 baseline / candidate 样本。
            </Text>
          </If>
          <Each of={experiments()} key={(exp) => exp.id}>
            {(exp, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col gap-1 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2 mb-1.5">
                <View class="flex-row items-center gap-1.5">
                  <Chip label={statusLabel(exp().status)} tone={statusTone(exp().status)} />
                  <Text class="font-mono text-[11px] text-faint flex-1 truncate">{exp().id}</Text>
                </View>
                <If when={samplesFor(exp().id).length === 0}>
                  <Text class="text-[11px] text-muted-foreground">还没有样本</Text>
                </If>
                <Each of={samplesFor(exp().id)} key={(sample) => sample.id}>
                  {(sample) => (
                    <Text class="font-mono text-[11px] text-muted-foreground">
                      {sample().fixture_id} · {sample().variant_id} ·{" "}
                      {sample().task_success && sample().checks_passed ? "通过" : "失败"} · {sample().duration_ms} ms
                    </Text>
                  )}
                </Each>
              </EntryView>
            )}
          </Each>
        </DetailSection>

        <DetailSection title="效果度量">
          <If when={effectiveness() === null}>
            <Text class="text-[11.5px] text-muted-foreground">
              暂无晋升前后对比数据（晋升后生效运行 ≥ 2 次才会给出结论）。
            </Text>
          </If>
          <If when={effectiveness() !== null}>
            <View class="flex-col gap-1">
              <View class="flex-row items-center gap-1.5">
                <Chip label={verdictLabel(effectiveness()!.verdict)} tone={verdictTone(effectiveness()!.verdict)} />
                <If when={effectiveness()!.observation_kind !== ""}>
                  <Text class="text-[11px] text-faint">{kindLabel(effectiveness()!.observation_kind)}</Text>
                </If>
                <If when={effectiveness()!.rollback_recommended}>
                  <Chip label="建议回滚" tone="warning" />
                </If>
              </View>
              <If when={effectiveness()!.observation_kind !== ""}>
                <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
                  晋升前 {effectiveness()!.rate_before.toFixed(2)} 次/运行（{effectiveness()!.occurrences_before}/
                  {effectiveness()!.runs_before}） → 晋升后 {effectiveness()!.rate_after.toFixed(2)} 次/运行（
                  {effectiveness()!.occurrences_after}/{effectiveness()!.runs_after}）
                  {effectiveness()!.change_pct !== null && effectiveness()!.change_pct !== undefined
                    ? ` · ${effectiveness()!.change_pct! > 0 ? "+" : ""}${effectiveness()!.change_pct!.toFixed(0)}%`
                    : ""}
                </Text>
              </If>
            </View>
          </If>
        </DetailSection>

        <DetailSection title="晋升记录" extra={() => String(promotions().length)}>
          <If when={promotions().length === 0}>
            <Text class="text-[11.5px] text-muted-foreground">还没有晋升记录。</Text>
          </If>
          <Each of={promotions()} key={(promo) => promo.id}>
            {(promo) => (
              <View class="flex-row items-center gap-1.5 py-1">
                <Chip
                  label={promo().decision === "promoted" ? "已晋升" : "已回滚"}
                  tone={promo().decision === "promoted" ? "success" : "warning"}
                />
                <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                  {promo().approved_by || "-"}
                  {promo().evidence_json?.samples ? ` · 实验样本 ${promo().evidence_json?.samples}` : ""}
                  {promo().rolled_back_at ? " · 已回滚" : ""}
                </Text>
                <If when={!!promo().override_reason}>
                  <Chip label="跳过验证" tone="warning" />
                </If>
                <Text class="text-[10.5px] text-faint">{relativeTime(promo().created_at)}</Text>
              </View>
            )}
          </Each>
        </DetailSection>

        <DetailSection title="元数据">
          <View class="flex-col gap-1">
            <Text class="font-mono text-[11px] text-faint">id {selected()!.id}</Text>
            <If when={!!selected()!.target_id}>
              <Text class="font-mono text-[11px] text-faint">target {selected()!.target_id}</Text>
            </If>
            <If when={!!selected()!.proposed_change?.auto_key}>
              <Text class="font-mono text-[11px] text-faint">observes {selected()!.proposed_change?.auto_key}</Text>
            </If>
            <If when={selected()!.baseline_revision !== null && selected()!.baseline_revision !== undefined}>
              <Text class="font-mono text-[11px] text-faint">
                rev {selected()!.baseline_revision ?? "-"} → {selected()!.candidate_revision ?? "-"}
              </Text>
            </If>
            <Text class="text-[11px] text-faint">更新于 {relativeTime(selected()!.updated_at)}</Text>
          </View>
        </DetailSection>
      </SwitchView>
    </If>
  );
}
