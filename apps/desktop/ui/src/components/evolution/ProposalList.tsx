import { Disclosure } from "../../ui/Disclosure";
import { EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { computed, signal, Text, View } from "nsh";
import { Input } from "../../ui/input";
import type { StoreCore } from "../../state/core";
import type { EvolutionState } from "../../state/evolution";
import type { EvolutionProposal } from "../../types";
import { DEFAULT_OVERRIDE_REASON, proposalActionState, promotionImpact } from "../../lib/evolutionPlan";
import { relativeTime } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { statusLabel, statusTone, targetLabel, truncateText } from "./labels";
import { generatedLabel, proposalBody, proposalTitle } from "./model";
import { ProposalDetailContent } from "./ProposalDetail";
import { CodePatchSection } from "./CodePatchSection";
import { ReplayExperimentBox } from "./ReplayExperimentBox";
import { isCodePatchProposal, levelForProposal, proposalMatchesLevel, type EvolutionLevelId } from "../../lib/evolutionLevels";
import { defaultScopeModeOf, isProjectBindableKind, proposalScopeBadge } from "../../lib/evolutionScope";

const FILTERS: { id: "all" | "pending" | "promoted" | "closed"; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "pending", label: "待处理" },
  { id: "promoted", label: "已采纳" },
  { id: "closed", label: "已关闭" },
];

const PENDING_STATUSES = ["proposed", "candidate", "experimenting", "eligible", "awaiting_approval", "inconclusive"];
const CLOSED_STATUSES = ["rejected", "rolled_back"];

export function ProposalList(props: { state: EvolutionState & Pick<StoreCore, "project" | "projects"> }) {
  const s = props.state;
  const openDetailId = signal<string | null>(null);
  const advancedOpenId = signal<string | null>(null);
  const scopeModes = signal<Record<string, "project" | "global">>({});

  const scopeModeOf = (p: EvolutionProposal): "project" | "global" =>
    scopeModes()[p.id] || defaultScopeModeOf(p);
  const setScopeMode = (id: string, mode: "project" | "global") => {
    scopeModes.update((m) => ({ ...m, [id]: mode }));
  };

  const filtered = computed(() => {
    const filter = s.evolutionFilter();
    return s.proposals().filter((p) => {
      if (!proposalMatchesLevel(p, (s.evolutionLevelFilter() || "all") as EvolutionLevelId | "all")) return false;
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
    <SwitchView identity={s.evolutionFilter() + ":" + s.evolutionLevelFilter()} preset={DETAIL_IN} testID="proposal-filter-motion" class="flex-col gap-2.5">
      <View class="flex-row items-center gap-1.5 flex-wrap">
        <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>
          配置与策略提案 ({filtered().length})
        </Text>
        <Text class="text-[11px] text-faint flex-1 truncate">每张卡片标明「采纳后改什么、在哪里生效」</Text>
        <Each of={FILTERS} key={(f) => f.id}>
          {(filter) => (
            <Btn
              variant="pill"
              active={s.evolutionFilter() === filter().id}
              style={{ height: 26 }}
              onPress={() => s.setEvolutionFilter(filter().id)}
              testID={"evolution-filter-" + filter().id}
            >
              <Text class="text-[11.5px]">{filter().label}</Text>
            </Btn>
          )}
        </Each>
      </View>
      <If when={filtered().length === 0}>
        <View class="rounded-[10px] border border-border bg-surface px-3.5 py-4">
          <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
            当前筛选下没有提案。完成几次对话或团队任务后，系统会自动采集信号并生成待审提案；也可点上方「提炼待审提案」立即生成。
          </Text>
        </View>
      </If>

      <Each of={filtered()} key={(p) => p.id}>
        {(proposal, index) => {
          const impact = () => promotionImpact(proposal(), s.project()?.name);
          const action = () => proposalActionState(proposal().status, validatedIds().has(proposal().id));
          return (
            <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25}
              class={
                "flex-col gap-2.5 rounded-[10px] border bg-surface px-3.5 py-3 " +
                (s.evolutionSelectedId() === proposal().id ? "border-primary" : "border-border")
              }
              testID={"proposal-card-" + proposal().id}
            >
              <SwitchView identity={proposal().status} preset={DETAIL_IN} class="flex-row items-center gap-1.5 flex-wrap">
                <Chip label={statusLabel(proposal().status)} tone={statusTone(proposal().status)} />
                <Chip label={levelForProposal(proposal())} tone="default" />
                <Chip label={targetLabel(proposal().target_kind)} tone="accent" />
                <Chip
                  label={proposalScopeBadge(proposal(), s.projects(), s.project()?.id)}
                  tone={proposalScopeBadge(proposal(), s.projects(), s.project()?.id) === "全局" ? "default" : "accent"}
                />
                <If when={!!proposal().proposed_change?.revised_from}>
                  <Chip label="迭代重提" tone="warning" />
                </If>
                <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>
                  {proposalTitle(proposal())}
                </Text>
                <Text class="text-[11px] text-faint">{relativeTime(proposal().updated_at)}</Text>
              </SwitchView>

              <If when={isCodePatchProposal(proposal())}>
                <CodePatchSection state={s} proposal={proposal} />
              </If>
              <If when={!isCodePatchProposal(proposal()) && proposalBody(proposal()) !== ""}>
                <View class="rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
                  <Text class="font-mono text-[11.5px] text-foreground" style={{ lineHeight: 17 }}>
                    {truncateText(proposalBody(proposal()), 900)}
                  </Text>
                </View>
              </If>
              <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
                依据：{proposal().hypothesis}
              </Text>
              <Text class="text-[11px] text-faint truncate">
                {`id ${proposal().id.slice(0, 8)} · ${generatedLabel(proposal())}${proposal().target_id ? ` · ${proposal().target_id}` : ""}`}
              </Text>

              <View class="flex-col gap-1 rounded-[8px] border border-border bg-surface px-2.5 py-2" testID={"impact-box-" + proposal().id}>
                <View class="flex-row items-center gap-2">
                  <Text class="text-[11.5px] text-accent" style={{ fontWeight: 600 }}>
                    采纳后改什么：{impact().consumer}
                  </Text>
                </View>
                <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
                  生效位置：{impact().where}
                </Text>
                <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
                  {impact().detail}
                </Text>
              </View>

              <If when={isProjectBindableKind(proposal().target_kind) && action().mode !== "none"}>
                <View class="flex-row items-center gap-1.5">
                  <Text class="text-[11px] text-muted-foreground">
                    {proposal().target_kind === "knowledge" ? "经验作用范围" : "作用范围"}
                  </Text>
                  <Btn
                    variant="pill"
                    active={scopeModeOf(proposal()) === "project"}
                    style={{ height: 24 }}
                    onPress={() => setScopeMode(proposal().id, "project")}
                    testID={"scope-mode-project-" + proposal().id}
                  >
                    <Text class="text-[11px]">{s.project() ? `本项目（${s.project()!.name}）` : "当前项目"}</Text>
                  </Btn>
                  <Btn
                    variant="pill"
                    active={scopeModeOf(proposal()) === "global"}
                    style={{ height: 24 }}
                    onPress={() => setScopeMode(proposal().id, "global")}
                    testID={"scope-mode-global-" + proposal().id}
                  >
                    <Text class="text-[11px]">全局所有项目</Text>
                  </Btn>
                </View>
              </If>
              <If when={!isProjectBindableKind(proposal().target_kind) && action().mode !== "none"}>
                <Text class="text-[11px] text-faint">全局策略（所有项目共用，不按项目区分）</Text>
              </If>

              <View class="flex-row items-center gap-1.5 flex-wrap">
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
                  <Text class="text-[11.5px]">{openDetailId() === proposal().id ? "收起详情" : "查看完整提案"}</Text>
                </Btn>
                <If when={!!proposal().proposed_change?.lab_candidate_id}>
                  <Chip label={"Lab 候选 " + String(proposal().proposed_change?.lab_candidate_id).slice(0, 8)} tone="accent" />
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
                <If when={!isCodePatchProposal(proposal()) && action().mode !== "none"}>
                  <If
                    when={action().mode === "direct"}
                    else={
                      <Btn
                        variant="primary"
                        active={s.evolutionOverrideTarget() === proposal().id}
                        disabled={s.evolutionBusy()}
                        onPress={() => {
                          if (s.evolutionOverrideTarget() === proposal().id) s.cancelOverride();
                          else s.beginOverride(proposal().id);
                        }}
                        testID={"promote-" + proposal().id}
                      >
                        <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
                          {action().label}
                        </Text>
                      </Btn>
                    }
                  >
                    <Btn
                      variant="primary"
                      disabled={s.evolutionBusy()}
                      onPress={() =>
                        void s.promoteProposal(
                          proposal().id,
                          false,
                          undefined,
                          isProjectBindableKind(proposal().target_kind) ? scopeModeOf(proposal()) : "global",
                        )
                      }
                      testID={"promote-" + proposal().id}
                    >
                      <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>通过并生效</Text>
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

              <If when={s.evolutionOverrideTarget() === proposal().id}>
                <EntryView preset={CARD_IN} class="flex-col gap-2 rounded-[8px] border border-border bg-surface-2 px-3 py-2.5" testID="evolution-review-box">
                  <Text class="text-[11.5px] text-foreground" style={{ lineHeight: 17 }}>
                    确认采纳「{proposalTitle(proposal())}」→ 生效于：{impact().where}。采纳后可随时在下方「效果与回滚」或「生效中的版本」回滚。
                  </Text>
                  <Input
                    class="h-[30px] w-full"
                    value={s.evolutionOverrideReason()}
                    placeholder="采纳原因（会记录到审计，可修改）"
                    testID="evolution-override-reason"
                    onChange={(e) => s.setEvolutionOverrideReason(e.value)}
                  />
                  <View class="flex-row items-center justify-end gap-2">
                    <Btn variant="pill" onPress={() => s.cancelOverride()} testID="evolution-override-cancel">
                      <Text class="text-[12px]">取消</Text>
                    </Btn>
                    <Btn
                      variant="primary"
                      disabled={s.evolutionBusy() || !s.evolutionOverrideReason().trim()}
                      onPress={() =>
                        void s.promoteProposal(
                          proposal().id,
                          true,
                          s.evolutionOverrideReason() || DEFAULT_OVERRIDE_REASON,
                          isProjectBindableKind(proposal().target_kind) ? scopeModeOf(proposal()) : "global",
                        )
                      }
                      testID="evolution-override-confirm"
                    >
                      <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>确认采纳</Text>
                    </Btn>
                  </View>
                </EntryView>
              </If>

              <If when={!isCodePatchProposal(proposal())}>
                <ReplayExperimentBox state={s} proposal={proposal} />
              </If>

              <View class="flex-row items-center gap-2 pt-0.5">
                <Btn
                  variant="pill"
                  active={advancedOpenId() === proposal().id}
                  style={{ height: 24 }}
                  onPress={() => advancedOpenId.set(advancedOpenId() === proposal().id ? null : proposal().id)}
                  testID={"exp-advanced-" + proposal().id}
                >
                  <Text class="text-[11px] text-muted-foreground">外部评测样本账本（高级）</Text>
                </Btn>
                <Text class="text-[10.5px] text-faint flex-1 truncate">手工录入外部 benchmark 样本；不会自动跑测试</Text>
              </View>

              <Disclosure open={advancedOpenId() === proposal().id} content={<View class="flex-col gap-1.5 rounded-[8px] border border-border bg-surface-2 px-3 py-2">
                  <View class="flex-row items-center gap-2">
                    <Text class="text-[11px] text-foreground" style={{ fontWeight: 600 }}>手工评测样本（外部 benchmark 录入）</Text>
                    <View style={{ flex: 1 }} />
                    <Btn
                      variant="pill"
                      disabled={s.evolutionBusy()}
                      onPress={() => void s.createEvolutionExperiment(proposal().id)}
                      testID={"create-exp-" + proposal().id}
                    >
                      <Text class="text-[11.5px]">新建实验记录</Text>
                    </Btn>
                  </View>
                  <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
                    这里只登记你在外部已经跑好的 baseline / candidate 样本并做统计对比，点击按钮不会在你的代码上执行测试。对比通过（≥ 配对样本阈值）后上方按钮变为「通过并生效」。
                  </Text>
                  <If when={experimentsFor(proposal().id).length === 0}>
                    <Text class="text-[11.5px] text-muted-foreground">还没有样本记录。</Text>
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
                          <View class="flex-row items-center gap-1.5 pt-1 flex-wrap">
                            <Input
                              class="h-[28px] w-[72px]"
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
                              class="h-[28px] w-[84px]"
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
                </View>} />

              <If when={openDetailId() === proposal().id}>
                <EntryView preset={DETAIL_IN} class="flex-col"><ProposalDetailContent
                  state={s}
                  onClose={() => {
                    openDetailId.set(null);
                    s.selectEvolutionProposal(null);
                  }}
                /></EntryView>
              </If>
            </EntryView>
          );
        }}
      </Each>
    </SwitchView>
  );
}
