import { computed, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import type { AppState } from "../../store";
import type { EvolutionProposal } from "../../types";
import { relativeTime } from "../../ui/format";
import { Btn, Chip, inputClass } from "../../ui/primitives";
import {
  statusLabel,
  statusTone,
  targetLabel,
  truncateText,
} from "./labels";
import { generatedLabel, proposalBody, proposalTitle } from "./model";
import { ProposalDetailContent } from "./ProposalDetail";

const FILTERS: { id: "all" | "pending" | "promoted" | "closed"; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "pending", label: "待处理" },
  { id: "promoted", label: "已晋升" },
  { id: "closed", label: "已拒绝" },
];

const PENDING_STATUSES = ["proposed", "candidate", "experimenting", "eligible", "awaiting_approval"];
const CLOSED_STATUSES = ["rejected", "inconclusive"];

function canAct(status: string): boolean {
  return status !== "promoted" && !CLOSED_STATUSES.includes(status);
}

/** Proposals with evidence: draft preview, experiment samples, validated/override promotion. */
export function ProposalList(props: { state: AppState }) {
  const s = props.state;
  const openDetailId = signal<string | null>(null);

  const filtered = computed(() => {
    const filter = s.evolutionFilter();
    return s.proposals().filter((p) => {
      if (filter === "all") return true;
      if (filter === "pending") return PENDING_STATUSES.includes(p.status);
      if (filter === "promoted") return p.status === "promoted";
      return CLOSED_STATUSES.includes(p.status);
    });
  });

  const validatedIds = computed(() => {
    const ids = new Set<string>();
    for (const exp of s.experiments()) {
      if (exp.status === "evaluated") ids.add(exp.proposal_id);
    }
    return ids;
  });

  const experimentsFor = (proposalId: string) =>
    s.experiments().filter((exp) => exp.proposal_id === proposalId);

  const samplesFor = (experimentId: string) => s.experimentSamples()[experimentId] || [];

  return (
    <View class="flex-col gap-2">
      <View class="flex-row items-center gap-1.5">
        <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
          候选提案 (Proposals)
        </Text>
        <View style={{ flex: 1 }} />
        <Each of={FILTERS} key={(f) => f.id}>
          {(filter) => (
            <Btn
              variant="pill"
              active={s.evolutionFilter() === filter().id}
              onPress={() => s.setEvolutionFilter(filter().id)}
              testID={"evolution-filter-" + filter().id}
            >
              <Text class="text-[11.5px]">{filter().label}</Text>
            </Btn>
          )}
        </Each>
      </View>
      <If when={filtered().length === 0}>
        <Text class="text-[12.5px] text-muted-foreground">
          没有符合条件的候选。点「自动进化」会把重复出现的浪费提炼成待验证候选（可选用模型起草）；通过后立即生效。
        </Text>
      </If>
      <Each of={filtered()} key={(p) => p.id}>
        {(proposal) => (
          <View
            class={
              "flex-col gap-2 rounded-[10px] border bg-surface px-3.5 py-3 " +
              (s.evolutionSelectedId() === proposal().id ? "border-primary" : "border-border")
            }
            testID={"proposal-card-" + proposal().id}
          >
            <View class="flex-row items-center gap-2">
              <Chip label={statusLabel(proposal().status)} tone={statusTone(proposal().status)} />
              <Chip label={targetLabel(proposal().target_kind)} tone="accent" />
              <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                {proposalTitle(proposal())}
              </Text>
              <Text class="text-[11px] text-faint">{relativeTime(proposal().updated_at)}</Text>
            </View>
            <If when={proposalBody(proposal()) !== ""}>
              <View class="rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
                <Text class="font-mono text-[11.5px] text-foreground" style={{ lineHeight: 17 }}>
                  {truncateText(proposalBody(proposal()), 700)}
                </Text>
              </View>
            </If>
            <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
              {proposal().hypothesis}
            </Text>
            <View class="flex-row items-center gap-2">
              <Text class="text-[11px] text-faint flex-1 truncate">
                id {proposal().id.slice(0, 8)} · {generatedLabel(proposal())}
                {proposal().target_id ? ` · ${proposal().target_id}` : ""}
                {proposal().baseline_revision !== null && proposal().baseline_revision !== undefined
                  ? ` · rev ${proposal().baseline_revision ?? "-"} → ${proposal().candidate_revision ?? "-"}`
                  : ""}
              </Text>
            </View>

            <View class="flex-col gap-1.5 rounded-[8px] border border-border bg-surface-2 px-3 py-2">
              <View class="flex-row items-center gap-2">
                <Text class="text-[10.5px] text-faint uppercase tracking-[0.05em]">实验验证</Text>
                <View style={{ flex: 1 }} />
                <Btn
                  variant="pill"
                  disabled={s.evolutionBusy()}
                  onPress={() => void s.createEvolutionExperiment(proposal().id)}
                  testID={"create-exp-" + proposal().id}
                >
                  <Text class="text-[11.5px]">新建实验</Text>
                </Btn>
              </View>
              <If when={experimentsFor(proposal().id).length === 0}>
                <Text class="text-[11.5px] text-muted-foreground">
                  还没有实验。新建实验并记录 baseline / candidate 样本后点「对比样本」，结论会更新候选状态；没有实验证据时只能跳过验证并填写原因。
                </Text>
              </If>
              <Each of={experimentsFor(proposal().id)} key={(exp) => exp.id}>
                {(exp) => (
                  <View class="flex-col gap-1 rounded-[8px] border border-border bg-surface px-2.5 py-2">
                    <View class="flex-row items-center gap-2">
                      <Chip label={statusLabel(exp().status)} tone={statusTone(exp().status)} />
                      <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                        实验 {exp().id.slice(0, 8)} · 样本 {samplesFor(exp().id).length}
                      </Text>
                      <Btn
                        variant="pill"
                        disabled={s.evolutionBusy()}
                        onPress={() => s.beginEvolutionSample(exp().id)}
                        testID={"record-sample-" + exp().id}
                      >
                        <Text class="text-[11.5px]">记录样本</Text>
                      </Btn>
                      <Btn
                        variant="pill"
                        disabled={s.evolutionBusy()}
                        onPress={() => void s.compareEvolutionExperiment(exp().id)}
                        testID={"compare-exp-" + exp().id}
                      >
                        <Text class="text-[11.5px]">对比样本</Text>
                      </Btn>
                    </View>
                    <Each of={samplesFor(exp().id)} key={(sample) => sample.id}>
                      {(sample) => (
                        <Text class="font-mono text-[11px] text-muted-foreground">
                          {sample().fixture_id} · {sample().variant_id} ·{" "}
                          {sample().task_success && sample().checks_passed ? "通过" : "失败"} · {sample().duration_ms} ms
                        </Text>
                      )}
                    </Each>
                    <If
                      when={
                        s.evolutionSampleDraft() !== null &&
                        s.evolutionSampleDraft()!.experimentId === exp().id
                      }
                    >
                      <View class="flex-row items-center gap-1.5 pt-1">
                        <Input
                          class={inputClass + " h-[28px] w-[72px]"}
                          value={s.evolutionSampleDraft()!.fixture}
                          placeholder="fixture"
                          testID="evolution-sample-fixture"
                          onChange={(e) => s.updateEvolutionSampleDraft({ fixture: e.value })}
                        />
                        <Btn
                          variant="pill"
                          active={s.evolutionSampleDraft()!.variant === "baseline"}
                          onPress={() => s.updateEvolutionSampleDraft({ variant: "baseline" })}
                          testID="evolution-sample-variant-baseline"
                        >
                          <Text class="text-[11.5px]">baseline</Text>
                        </Btn>
                        <Btn
                          variant="pill"
                          active={s.evolutionSampleDraft()!.variant === "candidate"}
                          onPress={() => s.updateEvolutionSampleDraft({ variant: "candidate" })}
                          testID="evolution-sample-variant-candidate"
                        >
                          <Text class="text-[11.5px]">candidate</Text>
                        </Btn>
                        <Btn
                          variant="pill"
                          active={s.evolutionSampleDraft()!.passed}
                          onPress={() => s.updateEvolutionSampleDraft({ passed: !s.evolutionSampleDraft()!.passed })}
                          testID="evolution-sample-passed"
                        >
                          <Text class="text-[11.5px]">{s.evolutionSampleDraft()!.passed ? "通过" : "失败"}</Text>
                        </Btn>
                        <Input
                          class={inputClass + " h-[28px] w-[84px]"}
                          value={s.evolutionSampleDraft()!.durationMs}
                          placeholder="耗时 ms"
                          testID="evolution-sample-duration"
                          onChange={(e) => s.updateEvolutionSampleDraft({ durationMs: e.value })}
                        />
                        <Btn
                          variant="primary"
                          disabled={s.evolutionBusy()}
                          onPress={() => void s.recordEvolutionSample()}
                          testID="evolution-sample-save"
                        >
                          <Text class="text-[11.5px] text-primary-foreground">保存样本</Text>
                        </Btn>
                        <Btn variant="pill" onPress={() => s.cancelEvolutionSample()} testID="evolution-sample-cancel">
                          <Text class="text-[11.5px]">取消</Text>
                        </Btn>
                      </View>
                    </If>
                  </View>
                )}
              </Each>
            </View>

            <View class="flex-row items-center gap-2">
              <Btn
                variant="pill"
                active={openDetailId() === proposal().id}
                onPress={() => {
                  const next = openDetailId() === proposal().id ? null : proposal().id;
                  openDetailId.set(next);
                  s.selectEvolutionProposal(next);
                }}
                testID={"select-proposal-" + proposal().id}
              >
                <Text class="text-[11.5px]">{openDetailId() === proposal().id ? "收起详情" : "详情"}</Text>
              </Btn>
              <If when={!!proposal().proposed_change?.lab_candidate_id}>
                <Chip
                  label={"Lab 候选 " + String(proposal().proposed_change?.lab_candidate_id).slice(0, 8)}
                  tone="accent"
                />
              </If>
              <If when={s.project() !== null && !proposal().proposed_change?.lab_candidate_id}>
                <Btn
                  variant="pill"
                  disabled={s.evolutionBusy()}
                  onPress={() => void s.sendProposalToLab(proposal().id)}
                  testID={"to-lab-" + proposal().id}
                >
                  <Text class="text-[11.5px]">送入实验室</Text>
                </Btn>
              </If>
              <View style={{ flex: 1 }} />
              <If when={canAct(proposal().status)}>
                <If when={validatedIds().has(proposal().id)}>
                  <Btn
                    variant="primary"
                    disabled={s.evolutionBusy()}
                    onPress={() => void s.promoteProposal(proposal().id)}
                    testID={"promote-" + proposal().id}
                  >
                    <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>通过</Text>
                  </Btn>
                </If>
                <If when={!validatedIds().has(proposal().id)}>
                  <Btn
                    variant="pill"
                    disabled={s.evolutionBusy()}
                    onPress={() => s.beginOverride(proposal().id)}
                    testID={"promote-" + proposal().id}
                  >
                    <Text class="text-[12px]">跳过验证并晋升</Text>
                  </Btn>
                </If>
                <Btn
                  variant="pill"
                  disabled={s.evolutionBusy()}
                  onPress={() => void s.rejectProposal(proposal().id)}
                  testID={"reject-" + proposal().id}
                >
                  <Text class="text-[12px]">拒绝</Text>
                </Btn>
              </If>
            </View>
            <If when={openDetailId() === proposal().id}>
              <ProposalDetailContent
                state={s}
                onClose={() => {
                  openDetailId.set(null);
                  s.selectEvolutionProposal(null);
                }}
              />
            </If>
            <If when={s.evolutionOverrideTarget() === proposal().id}>
              <View class="flex-row items-center gap-2">
                <Input
                  class={inputClass + " h-[30px] flex-1"}
                  value={s.evolutionOverrideReason()}
                  placeholder="跳过验证的原因（必填，会记入晋升记录）"
                  testID="evolution-override-reason"
                  onChange={(e) => s.setEvolutionOverrideReason(e.value)}
                />
                <Btn
                  variant="primary"
                  disabled={s.evolutionBusy() || !s.evolutionOverrideReason().trim()}
                  onPress={() =>
                    void s.promoteProposal(proposal().id, true, s.evolutionOverrideReason())
                  }
                  testID="evolution-override-confirm"
                >
                  <Text class="text-[12px] text-primary-foreground">确认晋升</Text>
                </Btn>
                <Btn variant="pill" onPress={() => s.cancelOverride()} testID="evolution-override-cancel">
                  <Text class="text-[12px]">取消</Text>
                </Btn>
              </View>
            </If>
          </View>
        )}
      </Each>
    </View>
  );
}
